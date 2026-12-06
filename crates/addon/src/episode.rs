//! Which episode a stream's file is, read from its name, checked against the
//! episode that was asked for. Add-ons sometimes answer with a neighbouring
//! episode's file, and a show asked for by two ids (IMDb's season and episode,
//! an anime's Kitsu number) can bring back another episode under one of them.
//! A file that names another episode goes to the bottom of the list and is
//! never picked by itself; one that says nothing about its episode (a season
//! pack's name, a film-style title) is left as it is.
//!
//! An anime season after the first is the hard case: its Kitsu entry counts
//! from 1 again, so a file named with a bare number and no season ("Show -
//! 06") is as likely the first series' episode 6. A bare number within the
//! earlier seasons is read as theirs, unless the name says this season ("S2",
//! "2nd Season", the season's own title); the number counted from the start
//! of the show is this episode whatever the name.

use std::sync::LazyLock;

use regex::Regex;

use crate::types::Stream;

/// The episode a request was for, in every numbering it's known by.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WantedEpisode {
    /// Season and episode from an IMDb-style id (`tt…:2:5`).
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// The episode's number in its anime entry: a Kitsu id's (`kitsu:N:5`), counted from 1 in every season.
    pub entry: Option<u32>,
    /// Counted from the start of the show: the absolute number the app knows for an anime episode.
    pub absolute: Vec<u32>,
    /// The season's own titles (a later anime season's, "Made Up Show: The Second Arc"), lower-case words.
    pub names: Vec<Vec<String>>,
    /// Alternate known season numbers (e.g., TVDB/TMDB season numbers when they differ from IMDb).
    pub seasons: Vec<u32>,
}

impl WantedEpisode {
    /// From the ids a stream request asked by, plus absolute numbers the app knows.
    /// `None` for a film (or anything without an episode): nothing to check.
    pub fn from_ids<'a>(ids: impl IntoIterator<Item = &'a str>, absolute: &[u32]) -> Option<Self> {
        let mut want = WantedEpisode { absolute: absolute.to_vec(), ..Default::default() };
        for id in ids {
            let parts: Vec<&str> = id.split(':').collect();
            let num = |i: usize| parts.get(i).and_then(|p| p.parse::<u32>().ok());
            match (parts.first().copied(), parts.len()) {
                // Single-entry anime catalog IDs (`kitsu:12:5`, `mal:16498:5`, `anilist:16498:5`, `anidb:9541:5`).
                (Some("kitsu" | "mal" | "anilist" | "anidb"), 3) => {
                    if let Some(n) = num(2) {
                        want.entry.get_or_insert(n);
                    }
                }
                // Catalog-scoped 3-part IDs where part 1 is a catalog show id, not a season.
                (Some("tmdb" | "tvdb" | "trakt"), 3) => {}
                (Some(prefix), n) if n >= 3 => {
                    if let (Some(s), Some(e)) = (num(n - 2), num(n - 1)) {
                        // Guard against unknown `<catalog>:<big_id>:<ep>` shapes putting a catalog ID into `season`.
                        let valid_season = prefix.starts_with("tt") || n >= 4 || s <= 99;
                        if valid_season {
                            want.season.get_or_insert(s);
                            want.episode.get_or_insert(e);
                        }
                    }
                }
                _ => {}
            }
        }
        want.absolute.sort_unstable();
        want.absolute.dedup();
        (want.episode.is_some() || want.entry.is_some() || !want.absolute.is_empty()).then_some(want)
    }

    /// The season's own titles, which a file may name it by instead of a number. Titles of a word
    /// or two shorter than 5 letters say too little to count.
    pub fn with_names<'a>(mut self, names: impl IntoIterator<Item = &'a str>) -> Self {
        self.names = names.into_iter().map(words).filter(|w| w.len() >= 2 || w.iter().any(|w| w.len() >= 5)).collect();
        self
    }

    /// Additional known season numbers (such as TVDB/TMDB season numbers) valid for this episode.
    pub fn with_seasons(mut self, seasons: impl IntoIterator<Item = u32>) -> Self {
        self.seasons.extend(seasons);
        self.seasons.sort_unstable();
        self.seasons.dedup();
        self
    }

    /// How many episodes the seasons before this one have, when this is a later season: the
    /// absolute number less the episode's number in its entry (or its IMDb season).
    pub fn earlier(&self) -> Option<u32> {
        let n = self.entry.or(self.episode)?;
        self.absolute.iter().filter(|&&a| a > n).map(|a| a - n).max()
    }
}

/// A text's words, lower-case, without punctuation.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// What a file's name says it is: one episode or a run of them, with or
/// without a season.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FileEpisode {
    pub season: Option<u32>,
    pub from: u32,
    pub to: u32,
    /// Without a season number, the name gives the season's own title: it's that season's episode.
    pub titled: bool,
    /// Explicit part/cour marker (e.g. "Part 2", "Cour 2") for split-cour season matching.
    pub has_part: bool,
    /// Explicit special/OVA marker (e.g. "OVA 01", "SP01", "Special 01").
    pub special: bool,
}

impl FileEpisode {
    fn has(&self, n: u32) -> bool {
        (self.from..=self.to).contains(&n)
    }

    /// A bare number a later season's file can't mean: one within the seasons before it.
    fn earlier_season(&self, want: &WantedEpisode) -> bool {
        self.season.is_none() && !self.titled && want.earlier().is_some_and(|k| self.to <= k)
    }

    /// Whether this file is the episode asked for.
    pub fn fits(&self, want: &WantedEpisode) -> bool {
        let is_special = self.special || self.season == Some(0);
        if want.season == Some(0) {
            if is_special {
                return want.episode.is_some_and(|e| self.has(e)) || want.entry.is_some_and(|e| self.has(e));
            }
            if self.season.is_none() && self.titled {
                return want.entry.or(want.episode).is_some_and(|e| self.has(e));
            }
            return false;
        }
        if is_special {
            return false;
        }

        let later = want.earlier().is_some();
        // Absolute numbers only apply to season-less files or Season 1 absolute-numbered packs of a later season.
        // Never match explicit `self.season == Some(s)` for `s >= 2` against an absolute number.
        if (self.season.is_none() || (self.season == Some(1) && later))
            && want.absolute.iter().any(|&n| self.has(n))
        {
            return true;
        }

        match self.season {
            Some(s) if want.season == Some(s) => {
                if want.episode.is_some_and(|e| self.has(e)) {
                    return true;
                }
                // Split-cour seasons share one IMDb season number while entry restarts at 1 (e.g. S3 Part 2 - 05).
                want.entry.is_some_and(|e| {
                    self.has(e) && (want.episode.is_none() || (want.episode != Some(e) && (self.has_part || self.titled)))
                })
            }
            Some(s) if want.season.is_none() => want.entry.is_some_and(|e| self.has(e)) && !(later && s == 1),
            Some(s) => {
                want.seasons.contains(&s)
                    && !(later && s == 1)
                    && (want.entry.is_some_and(|e| self.has(e)) || want.episode.is_some_and(|e| self.has(e)))
            }
            None if self.from != self.to && later && !self.titled => false,
            None if self.earlier_season(want) => false,
            None => want.entry.is_some_and(|e| self.has(e)) || want.episode.is_some_and(|e| self.has(e)),
        }
    }

    /// How a source list shows it: "Season 1, Episode 5", "Season 1, Episodes 5–6", "Episode 5",
    /// "Episodes 1–12". A bare number read as an earlier season's says so: "Season 1, Episode 6"
    /// when the request was for season 2, else "Episode 6 of an earlier season".
    pub fn label(&self, want: Option<&WantedEpisode>) -> String {
        let range = self.from != self.to;
        if self.special && self.season == Some(0) {
            return if range {
                format!("Specials {}–{}", self.from, self.to)
            } else {
                format!("Special {}", self.from)
            };
        }
        match self.season {
            Some(s) if range => format!("Season {s}, Episodes {}–{}", self.from, self.to),
            Some(s) => format!("Season {s}, Episode {}", self.from),
            None => match want.filter(|w| self.earlier_season(w)) {
                Some(w) if w.season == Some(2) && range => format!("Season 1, Episodes {}–{}", self.from, self.to),
                Some(w) if w.season == Some(2) => format!("Season 1, Episode {}", self.from),
                Some(_) if range => format!("Episodes {}–{} of an earlier season", self.from, self.to),
                Some(_) => format!("Episode {} of an earlier season", self.from),
                None if range => format!("Episodes {}–{}", self.from, self.to),
                None => format!("Episode {}", self.from),
            },
        }
    }
}

// "1x05", "1x5", but not "1920x1080".
static CROSS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])(\d{1,2})x(\d{1,3})(?:[^a-z0-9]|$)").unwrap());
static WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bseason[ ._]?(\d{1,2})[ ._-]*(?:episode|ep)[ ._]?(\d{1,4})\b").unwrap());
// Dot-separated anime absolute numbers (2–4 digits) bounded before a quality/source/codec token: "Show.324.1080p.WEB.x264".
static DOT_ABS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\.(\d{2,4})(?:v\d)?\.(?:2160p|1440p|1080[pi]|720[pi]|576[pi]|480[pi]|4k|uhd|web(?:[-.]?dl|rip)?|bluray|bdrip|brrip|hdtv|x264|x265|h\.?264|h\.?265|hevc|av1)\b",
    )
    .unwrap()
});
// Specials / OVAs: "OVA 01", "SP01", "Special 01", "OAD-02".
static SPECIAL_EP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])(?:ova|oad|special|sp)[ ._-]?(\d{1,3})(?:v\d)?(?:[^a-z0-9]|$)").unwrap());

#[inline]
fn is_ascii_sep(b: u8) -> bool {
    matches!(b, b' ' | b'.' | b'_' | b'-')
}

#[inline]
fn consume_one_ws(text: &str, pos: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if pos >= bytes.len() {
        return None;
    }
    let b = bytes[pos];
    if b < 0x80 {
        b.is_ascii_whitespace().then_some(pos + 1)
    } else if text.is_char_boundary(pos) {
        let ch = text[pos..].chars().next()?;
        ch.is_whitespace().then_some(pos + ch.len_utf8())
    } else {
        None
    }
}

#[inline]
fn skip_ws(text: &str, mut pos: usize) -> usize {
    while let Some(next) = consume_one_ws(text, pos) {
        pos = next;
    }
    pos
}

#[inline]
fn is_year(v: u32) -> bool {
    (1900..2100).contains(&v)
}

#[inline]
fn is_res_or_codec(v: u32) -> bool {
    matches!(v, 264 | 265 | 480 | 576 | 720 | 1080 | 1440 | 2160)
}

#[inline]
fn parse_ascii_digits(bytes: &[u8], start: usize, max: usize) -> Option<(u32, usize)> {
    let mut val: u32 = 0;
    let mut i = start;
    let limit = (start + max).min(bytes.len());
    while i < limit && bytes[i].is_ascii_digit() {
        val = val * 10 + (bytes[i] - b'0') as u32;
        i += 1;
    }
    (i > start).then_some((val, i))
}

#[inline]
fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    haystack.len() >= needle_lower.len()
        && haystack.windows(needle_lower.len()).any(|w| w.eq_ignore_ascii_case(needle_lower))
}

#[inline]
fn has_digit_x_digit(bytes: &[u8]) -> bool {
    bytes.len() >= 3
        && bytes.windows(3).any(|w| (w[1] == b'x' || w[1] == b'X') && w[0].is_ascii_digit() && w[2].is_ascii_digit())
}

#[inline]
fn at_ep_boundary(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    if pos >= bytes.len() {
        return true;
    }
    let b = bytes[pos];
    if b < 0x80 {
        !b.is_ascii_alphanumeric() && b != b'_'
    } else if text.is_char_boundary(pos) {
        !text[pos..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
    } else {
        false
    }
}

#[inline]
fn skip_version_suffix(text: &str, pos: usize) -> usize {
    let bytes = text.as_bytes();
    if pos + 2 <= bytes.len()
        && (bytes[pos] == b'v' || bytes[pos] == b'V')
        && bytes[pos + 1].is_ascii_digit()
        && at_ep_boundary(text, pos + 2)
    {
        pos + 2
    } else {
        pos
    }
}

/// Fast zero-regex scanner for `(?i)(?:^|[^a-z0-9])s(\d{1,2})[ ._-]?e(\d{1,4})(?:v\d)?(?:(?:-s\d{1,2}[ ._-]?e|-e?|e)(\d{1,4})\b)?`.
fn scan_season_ep(text: &str) -> Option<FileEpisode> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    if len < 4 {
        return None;
    }
    let mut i = 0;
    while i + 3 < len {
        let b = bytes[i];
        if (b == b's' || b == b'S')
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && bytes[i + 1].is_ascii_digit()
        {
            if let Some((season, mut p)) = parse_ascii_digits(bytes, i + 1, 2) {
                if p < len && matches!(bytes[p], b' ' | b'.' | b'_' | b'-') {
                    p += 1;
                }
                if p < len && (bytes[p] == b'e' || bytes[p] == b'E') {
                    if let Some((from, e_end)) = parse_ascii_digits(bytes, p + 1, 4) {
                        let mut to = from;
                        let after_from = skip_version_suffix(text, e_end);
                        let mut valid_from = at_ep_boundary(text, after_from);
                        let mut r = after_from;
                        let mut cross_season_end: Option<usize> = None;
                        if r < len && (bytes[r] == b'-' || bytes[r] == b'~') {
                            r += 1;
                            // Handle `S01E01-S01E22` (same-season range) and skip cross-season `S01E01-S02E24`.
                            let mut range_season_ok = true;
                            let mut cross_season = false;
                            if r + 2 < len && (bytes[r] == b's' || bytes[r] == b'S') && bytes[r + 1].is_ascii_digit() {
                                if let Some((s2, mut p2)) = parse_ascii_digits(bytes, r + 1, 2) {
                                    if p2 < len && matches!(bytes[p2], b' ' | b'.' | b'_' | b'-') {
                                        p2 += 1;
                                    }
                                    if p2 < len && (bytes[p2] == b'e' || bytes[p2] == b'E') {
                                        r = p2 + 1;
                                        if s2 == season {
                                            range_season_ok = true;
                                        } else {
                                            range_season_ok = false;
                                            cross_season = true;
                                        }
                                    } else {
                                        range_season_ok = false;
                                    }
                                }
                            } else if r < len && (bytes[r] == b'e' || bytes[r] == b'E') {
                                r += 1;
                            }
                            if cross_season {
                                if let Some((end_ep, r_end)) = parse_ascii_digits(bytes, r, 4) {
                                    let after_end = skip_version_suffix(text, r_end);
                                    if at_ep_boundary(text, after_end) && !is_year(end_ep) && !is_res_or_codec(end_ep) {
                                        cross_season_end = Some(after_end);
                                    }
                                }
                            } else if range_season_ok {
                                if let Some((end_ep, r_end)) = parse_ascii_digits(bytes, r, 4) {
                                    let after_end = skip_version_suffix(text, r_end);
                                    if at_ep_boundary(text, after_end)
                                        && end_ep > from
                                        && !is_year(end_ep)
                                        && !is_res_or_codec(end_ep)
                                    {
                                        to = end_ep;
                                        valid_from = true;
                                    }
                                }
                            }
                        } else if r < len && (bytes[r] == b'e' || bytes[r] == b'E') {
                            r += 1;
                            if let Some((end_ep, r_end)) = parse_ascii_digits(bytes, r, 4) {
                                let after_end = skip_version_suffix(text, r_end);
                                if at_ep_boundary(text, after_end)
                                    && end_ep > from
                                    && !is_year(end_ep)
                                    && !is_res_or_codec(end_ep)
                                {
                                    to = end_ep;
                                    valid_from = true;
                                }
                            }
                        }
                        if let Some(skip_to) = cross_season_end {
                            i = skip_to;
                            continue;
                        }
                        if valid_from {
                            return Some(FileEpisode {
                                season: Some(season),
                                from,
                                to,
                                titled: false,
                                has_part: has_part_marker(text),
                                special: season == 0,
                            });
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn cap_u32(m: Option<regex::Match>) -> Option<u32> {
    m?.as_str().parse().ok()
}

/// Zero-regex scanner for `(?i)(?:^|[^a-z0-9])(?:part|cour|pt)[ ._-]?(\d{1,2})(?:[^a-z0-9]|$)`.
fn has_part_marker(text: &str) -> bool {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i + 3 <= len {
        let b = bytes[i];
        let kw_len = if (b == b'p' || b == b'P') && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            if i + 4 <= len && bytes[i..i + 4].eq_ignore_ascii_case(b"part") {
                4
            } else if bytes[i + 1].eq_ignore_ascii_case(&b't') {
                2
            } else {
                0
            }
        } else if (b == b'c' || b == b'C')
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && i + 4 <= len
            && bytes[i..i + 4].eq_ignore_ascii_case(b"cour")
        {
            4
        } else {
            0
        };
        if kw_len > 0 {
            let mut p = i + kw_len;
            if p < len && is_ascii_sep(bytes[p]) {
                p += 1;
            }
            if let Some((_, end)) = parse_ascii_digits(bytes, p, 2) {
                if end == len || !bytes[end].is_ascii_alphanumeric() {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// Zero-regex scanner for `(?i)(?:^|[^a-z0-9])(?:s(\d{1,2})|season[ ._-]?(\d{1,2})|(\d{1,2})(?:st|nd|rd|th)[ ._-]season)(?:[^a-z0-9]|$)`.
fn extract_season_mark(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    if !bytes.iter().any(|&b| b == b's' || b == b'S') {
        return None;
    }
    let mut i = 0;
    while i < len {
        if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let b = bytes[i];
        if b == b's' || b == b'S' {
            // `season[ ._-]?(\d{1,2})`
            if i + 6 < len && bytes[i..i + 6].eq_ignore_ascii_case(b"season") {
                let mut p = i + 6;
                if p < len && is_ascii_sep(bytes[p]) {
                    p += 1;
                }
                if let Some((n, end)) = parse_ascii_digits(bytes, p, 2) {
                    if end == len || !bytes[end].is_ascii_alphanumeric() {
                        return Some(n);
                    }
                }
            }
            // `s(\d{1,2})`
            if let Some((n, end)) = parse_ascii_digits(bytes, i + 1, 2) {
                if end == len || !bytes[end].is_ascii_alphanumeric() {
                    return Some(n);
                }
            }
        } else if b.is_ascii_digit() {
            // `(\d{1,2})(?:st|nd|rd|th)[ ._-]season`
            if let Some((n, p)) = parse_ascii_digits(bytes, i, 2) {
                if p + 9 <= len
                    && is_ascii_sep(bytes[p + 2])
                    && bytes[p + 3..p + 9].eq_ignore_ascii_case(b"season")
                    && (p + 9 == len || !bytes[p + 9].is_ascii_alphanumeric())
                {
                    let ord = &bytes[p..p + 2];
                    if ord.eq_ignore_ascii_case(b"st")
                        || ord.eq_ignore_ascii_case(b"nd")
                        || ord.eq_ignore_ascii_case(b"rd")
                        || ord.eq_ignore_ascii_case(b"th")
                    {
                        return Some(n);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Zero-regex scanner for `(?i)(?:^|[^a-z0-9])(?:s(\d{1,2})\s?[-~]\s?s?(\d{1,2})|seasons?[ ._-]?(\d{1,2})\s?[-~]\s?(\d{1,2}))(?:[^a-z0-9]|$)`.
fn scan_season_range(text: &str) -> Option<(u32, u32)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    if !(bytes.contains(&b'-') || bytes.contains(&b'~')) || !bytes.iter().any(|&b| b == b's' || b == b'S') {
        return None;
    }
    let mut i = 0;
    while i + 3 < len {
        let b = bytes[i];
        if (b == b's' || b == b'S') && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            // `s(\d{1,2})\s?[-~]\s?s?(\d{1,2})` and cross-season `s(\d{1,2})e(\d{1,4})[-~]s(\d{1,2})e(\d{1,4})`
            if let Some((s1, mut p)) = parse_ascii_digits(bytes, i + 1, 2) {
                let mut had_ep1 = false;
                let mut ep_p = p;
                if ep_p < len && matches!(bytes[ep_p], b' ' | b'.' | b'_' | b'-') {
                    ep_p += 1;
                }
                if ep_p < len && (bytes[ep_p] == b'e' || bytes[ep_p] == b'E') {
                    if let Some((_, e1_end)) = parse_ascii_digits(bytes, ep_p + 1, 4) {
                        p = skip_version_suffix(text, e1_end);
                        had_ep1 = true;
                    }
                }
                if let Some(after_ws) = consume_one_ws(text, p) {
                    p = after_ws;
                }
                if p < len && (bytes[p] == b'-' || bytes[p] == b'~') {
                    p += 1;
                    if let Some(after_ws) = consume_one_ws(text, p) {
                        p = after_ws;
                    }
                    let has_s2 = p < len && (bytes[p] == b's' || bytes[p] == b'S');
                    if has_s2 {
                        p += 1;
                    }
                    if !had_ep1 || has_s2 {
                        if let Some((s2, mut end)) = parse_ascii_digits(bytes, p, 2) {
                            if had_ep1 {
                                if end < len && matches!(bytes[end], b' ' | b'.' | b'_' | b'-') {
                                    end += 1;
                                }
                                if end < len && (bytes[end] == b'e' || bytes[end] == b'E') {
                                    if let Some((_, e2_end)) = parse_ascii_digits(bytes, end + 1, 4) {
                                        let after_end = skip_version_suffix(text, e2_end);
                                        if at_ep_boundary(text, after_end) && s2 != s1 {
                                            return Some((s1, s2));
                                        }
                                    }
                                }
                            } else if end == len || !bytes[end].is_ascii_alphanumeric() {
                                return Some((s1, s2));
                            }
                        }
                    }
                }
            }
            // `seasons?[ ._-]?(\d{1,2})\s?[-~]\s?(\d{1,2})`
            if i + 6 < len && bytes[i..i + 6].eq_ignore_ascii_case(b"season") {
                let mut p = i + 6;
                if p < len && (bytes[p] == b's' || bytes[p] == b'S') {
                    p += 1;
                }
                if p < len && is_ascii_sep(bytes[p]) {
                    p += 1;
                }
                if let Some((s1, mut p)) = parse_ascii_digits(bytes, p, 2) {
                    if let Some(after_ws) = consume_one_ws(text, p) {
                        p = after_ws;
                    }
                    if p < len && (bytes[p] == b'-' || bytes[p] == b'~') {
                        p += 1;
                        if let Some(after_ws) = consume_one_ws(text, p) {
                            p = after_ws;
                        }
                        if let Some((s2, end)) = parse_ascii_digits(bytes, p, 2) {
                            if end == len || !bytes[end].is_ascii_alphanumeric() {
                                return Some((s1, s2));
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Zero-regex scanner for `(?i)(?:^|[^a-z0-9])(?:episode|ep|e)[ ._-]?(\d{1,4})(?:v\d)?(?:[-~](?:episode|ep|e)?[ ._-]?(\d{1,4})(?:v\d)?)?(?:[^a-z0-9]|$)`.
fn scan_ep_only(text: &str) -> Option<(u32, u32)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i + 1 < len {
        let b = bytes[i];
        if (b == b'e' || b == b'E') && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let kw_len = if i + 7 <= len && bytes[i..i + 7].eq_ignore_ascii_case(b"episode") {
                7
            } else if i + 2 <= len && bytes[i + 1].eq_ignore_ascii_case(&b'p') {
                2
            } else {
                1
            };
            let mut p = i + kw_len;
            if p < len && is_ascii_sep(bytes[p]) {
                p += 1;
            }
            if let Some((from, mut end)) = parse_ascii_digits(bytes, p, 4) {
                if end + 2 <= len && (bytes[end] == b'v' || bytes[end] == b'V') && bytes[end + 1].is_ascii_digit() {
                    end += 2;
                }
                if (end == len || !bytes[end].is_ascii_alphanumeric()) && !is_year(from) {
                    let mut to = from;
                    let mut r = end;
                    if r < len && (bytes[r] == b'-' || bytes[r] == b'~') {
                        r += 1;
                        if r + 7 <= len && bytes[r..r + 7].eq_ignore_ascii_case(b"episode") {
                            r += 7;
                            if r < len && is_ascii_sep(bytes[r]) {
                                r += 1;
                            }
                        } else if r + 2 <= len && bytes[r..r + 2].eq_ignore_ascii_case(b"ep") {
                            r += 2;
                            if r < len && is_ascii_sep(bytes[r]) {
                                r += 1;
                            }
                        } else if r < len && (bytes[r] == b'e' || bytes[r] == b'E') {
                            r += 1;
                            if r < len && is_ascii_sep(bytes[r]) {
                                r += 1;
                            }
                        }
                        if let Some((end_ep, mut r_end)) = parse_ascii_digits(bytes, r, 4) {
                            if r_end + 2 <= len
                                && (bytes[r_end] == b'v' || bytes[r_end] == b'V')
                                && bytes[r_end + 1].is_ascii_digit()
                            {
                                r_end += 2;
                            }
                            if at_ep_boundary(text, r_end)
                                && end_ep > from
                                && !is_year(end_ep)
                                && !is_res_or_codec(end_ep)
                            {
                                to = end_ep;
                            }
                        }
                    }
                    return Some((from, to));
                }
            }
        }
        i += 1;
    }
    None
}

/// Zero-alloc scanner replacing `DASH` (`(?i)(?:\s-\s|_-_)\s*(\d{1,4})(?:v\d)?(?:(?:-|(?:\s?~\s?))(\d{1,4})(?:v\d)?)?`).
fn scan_dash_episodes(text: &str) -> (Option<(u32, u32)>, Option<u32>) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut count = 0usize;
    let mut first = (0u32, 0u32, 0usize, 0usize, 0usize);
    let mut last = (0u32, 0u32, 0usize, 0usize, 0usize);
    let mut i = 0usize;
    while i + 3 < len {
        let full_start = i;
        let after_sep = if &bytes[i..i + 3] == b"_-_" {
            Some(i + 3)
        } else if let Some(w1_end) = consume_one_ws(text, i) {
            if w1_end < len && bytes[w1_end] == b'-' {
                consume_one_ws(text, w1_end + 1)
            } else {
                None
            }
        } else {
            None
        };
        let Some(after_sep) = after_sep else {
            i += 1;
            continue;
        };
        let d_start = skip_ws(text, after_sep);
        let Some((from, m1_end)) = parse_ascii_digits(bytes, d_start, 4) else {
            i += 1;
            continue;
        };
        let raw_first_len = m1_end - d_start;
        let mut after_m1 = m1_end;
        if after_m1 + 2 <= len
            && (bytes[after_m1] == b'v' || bytes[after_m1] == b'V')
            && bytes[after_m1 + 1].is_ascii_digit()
        {
            after_m1 += 2;
        }
        let mut full_end = after_m1;
        let mut opt_to: Option<u32> = None;
        if after_m1 < len {
            let range_start = if bytes[after_m1] == b'-' {
                Some(after_m1 + 1)
            } else {
                let mut r = after_m1;
                if let Some(after_ws) = consume_one_ws(text, r) {
                    r = after_ws;
                }
                if r < len && bytes[r] == b'~' {
                    r += 1;
                    if let Some(after_ws) = consume_one_ws(text, r) {
                        r = after_ws;
                    }
                    Some(r)
                } else {
                    None
                }
            };
            if let Some(rs) = range_start {
                if let Some((to_raw, mut m2_end)) = parse_ascii_digits(bytes, rs, 4) {
                    if m2_end + 2 <= len
                        && (bytes[m2_end] == b'v' || bytes[m2_end] == b'V')
                        && bytes[m2_end + 1].is_ascii_digit()
                    {
                        m2_end += 2;
                    }
                    opt_to = Some(to_raw);
                    full_end = m2_end;
                }
            }
        }
        let tail = &text[full_end..];
        let valid_tail = tail.is_empty()
            || tail.starts_with(|ch: char| ch.is_whitespace() || matches!(ch, '[' | '(' | '_' | '-'))
            || (tail.starts_with('.')
                && (2..=4).contains(&(tail.len() - 1))
                && tail[1..].bytes().all(|b| b.is_ascii_alphanumeric()));
        if valid_tail && !is_year(from) && !is_res_or_codec(from) {
            let to = opt_to.filter(|&t| t > from && !is_year(t) && !is_res_or_codec(t)).unwrap_or(from);
            let entry = (from, to, raw_first_len, full_start, full_end);
            if count == 0 {
                first = entry;
            }
            last = entry;
            count += 1;
        }
        i = full_end;
    }

    let mut dash_season = None;
    let found = if count == 2 {
        let (f0, t0, len0, _, end0) = first;
        let (f1, t1, _, start1, _) = last;
        if f0 == t0 && f1 == t1 && start1 == end0 && f1 > f0 && len0 >= 2 {
            // Spaced-dash batch range like "Show - 01 - 12 (1080p)" or "Show - 13 - 24".
            Some((f0, f1))
        } else {
            if f0 == t0 && (1..=20).contains(&f0) {
                dash_season = Some(f0);
            }
            Some((f1, t1))
        }
    } else if count > 2 {
        let (f0, t0, _, _, _) = first;
        let (fl, tl, _, _, _) = last;
        if f0 == t0 && (1..=20).contains(&f0) {
            dash_season = Some(f0);
        }
        Some((fl, tl))
    } else if count == 1 {
        Some((first.0, first.1))
    } else {
        None
    };
    (found, dash_season)
}

/// What one line of text says about its episode, if anything.
fn read_season(text: &str) -> Option<FileEpisode> {
    if let Some(ep) = scan_season_ep(text) {
        return Some(ep);
    }
    let bytes = text.as_bytes();
    if has_digit_x_digit(bytes) {
        for c in CROSS.captures_iter(text) {
            let (Some(s), Some(e)) = (cap_u32(c.get(1)), cap_u32(c.get(2))) else { continue };
            if s == 0 && e == 0 {
                continue;
            }
            return Some(FileEpisode {
                season: Some(s),
                from: e,
                to: e,
                titled: false,
                has_part: has_part_marker(text),
                special: s == 0,
            });
        }
    }
    if contains_ascii_ci(bytes, b"season") {
        if let Some(c) = WORDS.captures(text) {
            let s = cap_u32(c.get(1))?;
            let e = cap_u32(c.get(2))?;
            return Some(FileEpisode {
                season: Some(s),
                from: e,
                to: e,
                titled: false,
                has_part: has_part_marker(text),
                special: s == 0,
            });
        }
    }
    None
}

fn read_special(text: &str) -> Option<FileEpisode> {
    let bytes = text.as_bytes();
    if !bytes.iter().any(u8::is_ascii_digit) {
        return None;
    }
    if !(contains_ascii_ci(bytes, b"ova")
        || contains_ascii_ci(bytes, b"oad")
        || contains_ascii_ci(bytes, b"sp"))
    {
        return None;
    }
    let c = SPECIAL_EP.captures(text)?;
    let n = cap_u32(c.get(1))?;
    Some(FileEpisode { season: Some(0), from: n, to: n, titled: false, has_part: false, special: true })
}

fn read_number(text: &str) -> Option<FileEpisode> {
    let bytes = text.as_bytes();
    if !bytes.iter().any(u8::is_ascii_digit) {
        return None;
    }
    if let Some(sp) = read_special(text) {
        return Some(sp);
    }
    let has_dash = bytes.contains(&b'-')
        && (!text.is_ascii()
            || bytes.windows(3).any(|w| {
                w[1] == b'-'
                    && ((w[0].is_ascii_whitespace() && w[2].is_ascii_whitespace()) || (w[0] == b'_' && w[2] == b'_'))
            }));

    let mut dash_season: Option<u32> = None;
    let mut found: Option<(u32, u32)> = None;

    if has_dash {
        let (f, s) = scan_dash_episodes(text);
        found = f;
        dash_season = s;
    }

    if found.is_none() && bytes.iter().any(|&b| b == b'e' || b == b'E') {
        found = scan_ep_only(text);
    }

    if found.is_none() && bytes.contains(&b'.') {
        for c in DOT_ABS.captures_iter(text) {
            if let Some(n) = cap_u32(c.get(1)).filter(|&v| !is_year(v) && !is_res_or_codec(v)) {
                found = Some((n, n));
                break;
            }
        }
    }

    let (from, to) = found?;
    let season = extract_season_mark(text).or(dash_season);
    Some(FileEpisode {
        season,
        from,
        to,
        titled: false,
        has_part: has_part_marker(text),
        special: season == Some(0),
    })
}

/// The text a stream's episode is read from: `behaviorHints.filename` when it says, else the rows the add-on wrote.
fn file_name(stream: &Stream) -> Option<&str> {
    stream.behavior_hints.as_ref().and_then(|h| h.get("filename")).and_then(|f| f.as_str()).map(str::trim).filter(|s| !s.is_empty())
}

fn looks_like_video_file(line: &str) -> bool {
    let bytes = line.trim().as_bytes();
    const EXTS: &[&[u8]] = &[b".mkv", b".mp4", b".avi", b".webm", b".m2ts", b".mov", b".ts", b".flv"];
    EXTS.iter().any(|ext| bytes.len() > ext.len() && bytes[bytes.len() - ext.len()..].eq_ignore_ascii_case(ext))
}

fn parse_filename_path(path: &str) -> Option<FileEpisode> {
    let Some(sep) = path.rfind(['/', '\\']) else {
        return read_season(path).or_else(|| read_number(path));
    };
    let parent = &path[..sep];
    let base = &path[sep + 1..];
    if let Some(mut ep) = read_season(base).or_else(|| read_number(base)) {
        if ep.season.is_none() {
            ep.season = extract_season_mark(parent).or_else(|| read_season(parent).and_then(|p| p.season));
        }
        if !ep.has_part && has_part_marker(parent) {
            ep.has_part = true;
        }
        return Some(ep);
    }
    read_season(parent).or_else(|| read_number(parent))
}

/// Internal variant returning `(episode, title_text_checked_for_part)` so `file_episode_for` skips
/// duplicate `has_part_marker` scans when `title_text` was already checked.
fn file_episode_inner(stream: &Stream) -> Option<(FileEpisode, bool)> {
    let fname = file_name(stream);
    if let Some(found) = fname.and_then(parse_filename_path) {
        return Some((found, true));
    }
    let part_checked = fname.is_none();
    let mut first_line: Option<&str> = None;
    let mut first_season_range: Option<FileEpisode> = None;
    let mut pack_season: Option<Option<u32>> = None;
    let mut pack_has_part: Option<bool> = None;
    let mut file_line_ep: Option<FileEpisode> = None;

    for line in [stream.title.as_deref(), stream.description.as_deref()]
        .into_iter()
        .flatten()
        .flat_map(str::lines)
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        let is_first = first_line.is_none();
        if is_first {
            first_line = Some(line);
        }
        if let Some(mut found) = read_season(line) {
            if found.from == found.to {
                if !is_first && !found.has_part {
                    let first_has_part = *pack_has_part.get_or_insert_with(|| first_line.is_some_and(has_part_marker));
                    if first_has_part {
                        found.has_part = true;
                    }
                }
                return Some((found, part_checked));
            }
            if first_season_range.is_none() {
                if !is_first && !found.has_part {
                    let first_has_part = *pack_has_part.get_or_insert_with(|| first_line.is_some_and(has_part_marker));
                    if first_has_part {
                        found.has_part = true;
                    }
                }
                first_season_range = Some(found);
            }
            continue;
        }
        if !is_first && file_line_ep.is_none() && looks_like_video_file(line) {
            if let Some(mut found) = read_number(line) {
                if found.season.is_none() {
                    let first_season = *pack_season.get_or_insert_with(|| first_line.and_then(extract_season_mark));
                    found.season = first_season.or_else(|| first_season_range.and_then(|r| r.season));
                }
                if !found.has_part {
                    let first_has_part = *pack_has_part.get_or_insert_with(|| first_line.is_some_and(has_part_marker));
                    if first_has_part {
                        found.has_part = true;
                    }
                }
                file_line_ep = Some(found);
            }
        }
    }
    if let Some(ep) = file_line_ep {
        return Some((ep, part_checked));
    }
    if let Some(range) = first_season_range {
        return Some((range, part_checked));
    }
    first_line.and_then(read_number).map(|ep| (ep, part_checked))
}

/// The episode a stream's file names: `behaviorHints.filename` first, else the
/// rows the add-on wrote. A season and episode anywhere in them counts; a bare
/// number only in the file's name, the first non-empty line, or a filename-like line.
pub fn file_episode(stream: &Stream) -> Option<FileEpisode> {
    file_episode_inner(stream).map(|(ep, _)| ep)
}

fn first_non_empty_line(s: Option<&str>) -> Option<&str> {
    s?.lines().map(str::trim).find(|l| !l.is_empty())
}

fn text_matches_names_with_buf(text: &str, names: &[Vec<String>], spans: &mut Vec<(usize, usize)>) -> bool {
    if text.is_empty() || names.is_empty() {
        return false;
    }
    if text.is_ascii() {
        spans.clear();
        let bytes = text.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        while i < len {
            if !bytes[i].is_ascii_alphanumeric() {
                i += 1;
                continue;
            }
            let start = i;
            while i < len && bytes[i].is_ascii_alphanumeric() {
                i += 1;
            }
            spans.push((start, i));
        }
        names.iter().any(|name| {
            !name.is_empty()
                && spans.windows(name.len()).any(|w| {
                    w.iter()
                        .zip(name.iter())
                        .all(|(&(s, e), b)| e - s == b.len() && bytes[s..e].eq_ignore_ascii_case(b.as_bytes()))
                })
        })
    } else {
        let have = words(text);
        names.iter().any(|name| !name.is_empty() && have.windows(name.len()).any(|w| w == name.as_slice()))
    }
}

/// [`file_episode_for`] reusing `name_spans` across calls to avoid per-stream allocations.
pub(crate) fn file_episode_for_with_buf(
    stream: &Stream,
    want: &WantedEpisode,
    name_spans: &mut Vec<(usize, usize)>,
) -> Option<FileEpisode> {
    let (mut found, part_checked) = file_episode_inner(stream)?;
    let title_text = file_name(stream)
        .or_else(|| first_non_empty_line(stream.title.as_deref()))
        .or_else(|| first_non_empty_line(stream.description.as_deref()))
        .unwrap_or_default();
    if !want.names.is_empty() && (found.season.is_none() || want.entry.is_some_and(|e| want.episode != Some(e))) {
        found.titled = text_matches_names_with_buf(title_text, &want.names, name_spans);
    }
    if !found.has_part && !part_checked && has_part_marker(title_text) {
        found.has_part = true;
    }
    Some(found)
}

/// [`file_episode`], with the season's own titles (`want.names`) looked for in the file name or release line.
pub fn file_episode_for(stream: &Stream, want: &WantedEpisode) -> Option<FileEpisode> {
    let mut name_spans = Vec::new();
    file_episode_for_with_buf(stream, want, &mut name_spans)
}

/// Detects a season-only pack (no episode number) whose explicit season disagrees with `want`.
/// Returns a human label like `"Season 4"` when the pack is for another season, or `None` for
/// same-season packs, multi-season packs covering `want`, or streams without an explicit season.
pub fn wrong_season_pack(stream: &Stream, want: &WantedEpisode) -> Option<String> {
    let text = file_name(stream)
        .or_else(|| first_non_empty_line(stream.title.as_deref()))
        .or_else(|| first_non_empty_line(stream.description.as_deref()))?;
    // Multi-season pack (e.g., "S01-S04", "Seasons 1-4"): check whether any wanted season falls in range.
    if let Some((s1, s2)) = scan_season_range(text) {
        let (lo, hi) = if s1 <= s2 { (s1, s2) } else { (s2, s1) };
        let fits_any = want.season.is_some_and(|ws| (lo..=hi).contains(&ws))
            || want.seasons.iter().any(|&ws| (lo..=hi).contains(&ws))
            || want.season.is_none();
        return (!fits_any).then(|| format!("Seasons {lo}–{hi}"));
    }
    let season = extract_season_mark(text)?;
    let fits = match want.season {
        Some(ws) => ws == season || want.seasons.contains(&season),
        None => !(season == 1 && want.earlier().is_some()),
    };
    (!fits).then(|| format!("Season {season}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn named(title: &str) -> Stream {
        Stream { title: Some(title.into()), ..Default::default() }
    }
    fn file(name: &str) -> Stream {
        Stream {
            title: Some("Addon row".into()),
            behavior_hints: Some(json!({ "filename": name })),
            ..Default::default()
        }
    }
    fn read(title: &str) -> Option<(Option<u32>, u32, u32)> {
        file_episode(&named(title)).map(|f| (f.season, f.from, f.to))
    }
    fn want(ids: &[&str], absolute: &[u32]) -> WantedEpisode {
        WantedEpisode::from_ids(ids.iter().copied(), absolute).unwrap()
    }
    fn check_fits(w: &WantedEpisode, cases: &[(&str, Option<bool>)]) {
        for &(title, expected) in cases {
            assert_eq!(file_episode_for(&named(title), w).map(|f| f.fits(w)), expected, "{title}");
        }
    }

    #[test]
    fn parses_episode_patterns_and_ignores_noise() {
        for (title, expected) in [
            ("Made.Up.Show.S01E05.1080p.WEB.x264", Some((Some(1), 5, 5))),
            ("Made Up Show s2 e7 720p", Some((Some(2), 7, 7))),
            ("Made.Up.Show.S01E05E06.1080p", Some((Some(1), 5, 6))),
            ("Made.Up.Show.S01E05-E06.mkv", Some((Some(1), 5, 6))),
            ("Made.Up.Show.S01E05-06.mkv", Some((Some(1), 5, 6))),
            ("Made Up Show 1x05 HDTV", Some((Some(1), 5, 5))),
            ("Made Up Show Season 2 Episode 3", Some((Some(2), 3, 3))),
            ("Made.Up.Show.S01E05-1080p", Some((Some(1), 5, 5))),
            ("[Group] Made Up Show - 05 (1080p) [ABCD1234].mkv", Some((None, 5, 5))),
            ("[Group] Made Up Show - 05v2 [1080p]", Some((None, 5, 5))),
            ("[Group] Made Up Show - 01-12 [Batch]", Some((None, 1, 12))),
            ("Made Up Show E05 1080p", Some((None, 5, 5))),
            ("Made Up Show Ep 112", Some((None, 112, 112))),
            ("Made Up Show - 05.mkv", Some((None, 5, 5))),
            ("[Group] Made Up Show S2 - 06 (1080p)", Some((Some(2), 6, 6))),
            ("[Group] Made Up Show Season 2 - 06 [1080p]", Some((Some(2), 6, 6))),
            ("[Group] Made Up Show 2nd Season - 06 [1080p]", Some((Some(2), 6, 6))),
            ("Made Up Show 3rd Season Ep 06", Some((Some(3), 6, 6))),
            ("[Group] Made Up Show - 06 [x265 10bit]", Some((None, 6, 6))),
            ("[Group] Made Up Shows - 06", Some((None, 6, 6))),
            ("Made.Up.Show.S01.1080p.WEB.x264", None),
            ("Made Up Show Season 1 Complete 1080p", None),
            ("Public Domain Film (1927) 1920x1080 H.264 5.1", None),
            ("Made Up Film - 2024 [1080p]", None),
            ("Made.Up.Film.2010.2160p.WEB-DL.DDP5.1.HEVC", None),
            ("Made.Up.Show.S01.1080p\nMade.Up.Show.S01E04.mkv", Some((Some(1), 4, 4))),
            ("Made Up Show 1080p\nsize 1.2 GB - 12 files", None),
        ] {
            assert_eq!(read(title), expected, "{title}");
        }
        let mut s = file("Made.Up.Show.S01E06.mkv");
        s.title = Some("Made.Up.Show.S01E05.1080p".into());
        assert_eq!(file_episode(&s).map(|f| f.from), Some(6));
    }

    #[test]
    fn wanted_episode_and_season_matching() {
        assert_eq!(WantedEpisode::from_ids(["tt0000001"], &[]), None);
        assert_eq!(WantedEpisode::from_ids(["kitsu:12"], &[]), None);
        let w = want(&["tt0000001:2:5", "kitsu:12:17"], &[29]);
        assert_eq!((w.season, w.episode, w.entry, w.absolute), (Some(2), Some(5), Some(17), vec![29]));
        assert_eq!(want(&["kitsu:12:3"], &[]).entry, Some(3));
        assert_eq!(want(&["tt0000001:2:6", "kitsu:12:6"], &[176]).earlier(), Some(170));
        assert_eq!(want(&["tt0000001:1:6", "kitsu:12:6"], &[6]).earlier(), None);
        assert_eq!(want(&["kitsu:12:6"], &[]).earlier(), None);

        check_fits(
            &want(&["tt0000001:1:5"], &[]),
            &[
                ("Made.Up.Show.S01E05.1080p", Some(true)),
                ("Made.Up.Show.S01E06.1080p", Some(false)),
                ("Made.Up.Show.S02E05.1080p", Some(false)),
                ("Made.Up.Show.S01E04E05.1080p", Some(true)),
                ("[Group] Made Up Show - 05 [1080p]", Some(true)),
                ("Made Up Show E05", Some(true)),
                ("[Group] Made Up Show - 06 [1080p]", Some(false)),
                ("[Group] Made Up Show - 01-12 [Batch]", Some(true)),
                ("Made.Up.Show.S01.1080p", None),
            ],
        );
        check_fits(
            &want(&["tt0000001:2:5", "kitsu:12:5"], &[17]),
            &[
                ("[Group] Made Up Show - 17 (1080p)", Some(true)),
                ("[Group] Made Up Show S2 - 05 (1080p)", Some(true)),
                ("Made.Up.Show.S02E05.1080p", Some(true)),
                ("Made.Up.Show.S03E05.1080p", Some(false)),
                ("Made.Up.Show.S02E17.1080p", Some(false)),
                ("Made.Up.Show.S01E17.1080p", Some(true)),
                ("[Group] Made Up Show - 18 (1080p)", Some(false)),
                ("Made.Up.Show.S02E06.1080p", Some(false)),
            ],
        );
        check_fits(
            &want(&["kitsu:12:5"], &[]),
            &[
                ("Made.Up.Show.S02E05", Some(true)),
                ("[Group] Made Up Show - 05", Some(true)),
                ("[Group] Made Up Show - 06", Some(false)),
            ],
        );
        check_fits(
            &want(&["tt0000001:1:6", "kitsu:12:6"], &[6]),
            &[("[Group] Made Up Show - 06", Some(true)), ("Made.Up.Show.S01E06", Some(true))],
        );
        check_fits(&want(&["tt0000001:2:6", "kitsu:12:6"], &[]), &[("[Group] Made Up Show - 06", Some(true))]);
    }

    #[test]
    fn later_season_bare_numbers_titles_and_labels() {
        let w = want(&["tt0000001:2:6", "kitsu:12:6"], &[176]);
        check_fits(
            &w,
            &[
                ("[Group] Made Up Show - Ep006 [BDRip 1080p HEVC FLAC].mkv", Some(false)),
                ("[Group] Made Up Show - 06 (1080p)", Some(false)),
                ("[Group] Made Up Show - 01-12 [Batch]", Some(false)),
                ("Made.Up.Show.S01E06.1080p", Some(false)),
                ("[Group] Made Up Show Season 1 - 06", Some(false)),
                ("Made.Up.Show.S02E06.1080p.WEB", Some(true)),
                ("[Group] Made Up Show S2 - 06 (1080p)", Some(true)),
                ("[Group] Made Up Show 2nd Season - 06 [1080p]", Some(true)),
                ("[Group] Made Up Show - 176 (1080p)", Some(true)),
                ("[Group] Made Up Show - 171-182 [Batch]", Some(true)),
                ("Made.Up.Show.S05E06.1080p", Some(false)),
                ("Made.Up.Show.S02E07.1080p", Some(false)),
                ("[Group] Made Up Show - 177 (1080p)", Some(false)),
            ],
        );
        // Explicit alternate season via `with_seasons` still allows TVDB/TMDB season mismatch.
        let with_alt = w.clone().with_seasons([5]);
        check_fits(&with_alt, &[("Made.Up.Show.S05E06.1080p", Some(true)), ("Made.Up.Show.S04E06.1080p", Some(false))]);

        let lbl =
            file_episode_for(&named("[Group] Made Up Show - Ep006 [BDRip 1080p].mkv"), &w).map(|f| f.label(Some(&w)));
        assert_eq!(lbl.as_deref(), Some("Season 1, Episode 6"));

        let kitsu = want(&["kitsu:12:6"], &[176]);
        check_fits(
            &kitsu,
            &[
                ("[Group] Made Up Show - 06", Some(false)),
                ("[Group] Made Up Show S2 - 06", Some(true)),
                ("[Group] Made Up Show - 176", Some(true)),
            ],
        );
        let klbl = file_episode_for(&named("[Group] Made Up Show - 06"), &kitsu).map(|f| f.label(Some(&kitsu)));
        assert_eq!(klbl.as_deref(), Some("Episode 6 of an earlier season"));

        let titled = w.with_names(["Made Up Show: The Second Arc", "Arc", "Made Up Show Second Arc"]);
        assert_eq!(titled.names.len(), 2, "a one-word title shorter than 5 letters says too little");
        check_fits(
            &titled,
            &[
                ("[Group] Made Up Show - The Second Arc - 06 (1080p)", Some(true)),
                ("[Group] Made Up Show Second Arc - 06 [1080p]", Some(true)),
                ("[Group] Made Up Show - 06 (1080p)", Some(false)),
            ],
        );
        assert_eq!(
            file_episode_for(&file("[Group] Made Up Show The Second Arc - 06.mkv"), &titled).map(|f| f.fits(&titled)),
            Some(true)
        );

        let f = |season, from, to| {
            FileEpisode { season, from, to, titled: false, has_part: false, special: false }.label(None)
        };
        for (args, expected) in [
            ((Some(1), 5, 5), "Season 1, Episode 5"),
            ((Some(1), 5, 6), "Season 1, Episodes 5–6"),
            ((None, 5, 5), "Episode 5"),
            ((None, 1, 12), "Episodes 1–12"),
        ] {
            assert_eq!(f(args.0, args.1, args.2), expected);
        }
    }

    #[test]
    fn c1_multi_season_split_cour_batches_specials_and_description_titles() {
        // S04E26 must never match S02E01 (abs=26).
        let s2e1 = want(&["tt0000001:2:1", "kitsu:99:1"], &[26]);
        check_fits(
            &s2e1,
            &[
                ("Titan.Vanguard.S04E26.1080p.mkv", Some(false)),
                ("Titan.Vanguard.S01E26.1080p.mkv", Some(true)),
                ("[GrpA] Titan Vanguard - 26 (1080p).mkv", Some(true)),
            ],
        );

        // S02E05 / S04E05 must never match S03E05 when kitsu altId is present.
        let s3e5 = want(&["tt0000001:3:5", "kitsu:40:5"], &[42]);
        check_fits(
            &s3e5,
            &[
                ("Titan.Vanguard.S02E05.1080p", Some(false)),
                ("Titan.Vanguard.S04E05.1080p", Some(false)),
                ("Titan.Vanguard.S03E05.1080p", Some(true)),
            ],
        );

        // Split-cour season: S03E17 (entry=5, abs=54) accepts "S3 Part 2 - 05" but rejects Part 1's "S03E05".
        let split = want(&["tt0000001:3:17", "kitsu:55:5"], &[54]).with_names(["Titan Vanguard Season 3 Part 2"]);
        check_fits(
            &split,
            &[
                ("[GrpA] Titan Vanguard S3 Part 2 - 05 (1080p).mkv", Some(true)),
                ("Titan.Vanguard.S03E17.1080p.mkv", Some(true)),
                ("[GrpA] Titan Vanguard - 54 (1080p).mkv", Some(true)),
                ("Titan.Vanguard.S03E05.1080p.mkv", Some(false)),
            ],
        );

        // stream.description-only titled later season is recognized by file_episode_for.
        let titled_w = want(&["tt0000001:2:5", "kitsu:12:5"], &[29]).with_names(["Silver Harbor: Northern Arc"]);
        let desc_only = Stream {
            description: Some("\n[GrpA] Silver Harbor - Northern Arc - 05 (1080p)\n💾 1.4 GB".into()),
            ..Default::default()
        };
        let ep = file_episode_for(&desc_only, &titled_w).unwrap();
        assert!(ep.titled && ep.fits(&titled_w));

        // Batch 01-26 must NOT match S02E06 (abs=31, earlier=25).
        let s2e6 = want(&["tt0000001:2:6", "kitsu:13:6"], &[31]);
        check_fits(
            &s2e6,
            &[
                ("[GrpA] Silver Harbor - 01-26 [Batch]", Some(false)),
                ("[GrpA] Silver Harbor - 26-38 [Batch]", Some(true)),
            ],
        );

        // Non-kitsu 3-part anime catalog IDs (mal/anilist) must set entry, not season.
        let mal_w = want(&["mal:16498:5"], &[]);
        assert_eq!((mal_w.season, mal_w.episode, mal_w.entry), (None, None, Some(5)));
        let al_w = want(&["anilist:20958:7"], &[]);
        assert_eq!((al_w.season, al_w.episode, al_w.entry), (None, None, Some(7)));

        // Specials: bare "- 01" must not match S00E01; OVA/SP/Special markers are detected and rejected for S01E01.
        let sp = want(&["tt0000001:0:1"], &[]);
        check_fits(
            &sp,
            &[
                ("[GrpA] Silver Harbor - 01 (1080p)", Some(false)),
                ("[GrpA] Silver Harbor OVA 01 (1080p)", Some(true)),
                ("[GrpA] Silver Harbor SP01 (1080p)", Some(true)),
                ("Silver.Harbor.Special.01.1080p.mkv", Some(true)),
                ("Silver.Harbor.S00E01.1080p.mkv", Some(true)),
            ],
        );
        let reg = want(&["tt0000001:1:1"], &[]);
        check_fits(
            &reg,
            &[
                ("[GrpA] Silver Harbor OVA 01 (1080p)", Some(false)),
                ("[GrpA] Silver Harbor SP01 (1080p)", Some(false)),
                ("Silver.Harbor.Special.01.1080p.mkv", Some(false)),
            ],
        );
    }

    #[test]
    fn c2_paths_multiline_ranges_cross_dash_and_season_only_packs() {
        // Folder range must not override single-episode basename.
        let path_stream = file("Silver.Harbor.S02E01-E22/Silver.Harbor.S02E14.1080p.mkv");
        let ep = file_episode(&path_stream).unwrap();
        assert_eq!((ep.season, ep.from, ep.to), (Some(2), 14, 14));
        assert!(!ep.fits(&want(&["tt0000001:2:5"], &[])));
        // Basename without season inherits season context from parent folder.
        let path_ctx = file("Silver Harbor Season 2/Silver Harbor - 14.mkv");
        let ep_ctx = file_episode(&path_ctx).unwrap();
        assert_eq!((ep_ctx.season, ep_ctx.from, ep_ctx.to), (Some(2), 14, 14));

        // Multi-line pack on line 1 + actual file on line 2 prefers single-episode match.
        let pack_and_file = named("Silver.Harbor.S02E01-E22.1080p\nSilver.Harbor.S02E14.1080p.mkv");
        assert_eq!(file_episode(&pack_and_file).map(|f| (f.season, f.from, f.to)), Some((Some(2), 14, 14)));
        let season_pack_and_bare = named("Silver.Harbor.S02.Complete\nSilver Harbor - 14.mkv");
        assert_eq!(file_episode(&season_pack_and_bare).map(|f| (f.season, f.from, f.to)), Some((Some(2), 14, 14)));
        // Empty leading line skipped.
        assert_eq!(read("\n\n[GrpA] Silver Harbor - 05 (1080p)"), Some((None, 5, 5)));

        // CROSS single-digit episodes, excluding resolutions.
        assert_eq!(read("Silver Harbor 1x5 HDTV"), Some((Some(1), 5, 5)));
        assert_eq!(read("Silver Harbor 3x2 720p"), Some((Some(3), 2, 2)));
        assert_eq!(read("Silver Harbor 1920x1080"), None);
        assert_eq!(read("Silver Harbor 1280x720"), None);

        // scan_season_ep trailing boundary, S01E01-S01E22 ranges, year/res guard, and cross-season ranges.
        assert_eq!(read("s1e2a3b4"), None);
        assert_eq!(read("Silver.Harbor.S01E01-S01E22.1080p"), Some((Some(1), 1, 22)));
        assert_eq!(read("Silver.Harbor.S01E05v2.1080p"), Some((Some(1), 5, 5)));
        assert_eq!(read("Silver.Harbor.S01E05-2024.1080p"), Some((Some(1), 5, 5)));
        assert_eq!(read("Silver.Harbor.S01E05-1080.mkv"), Some((Some(1), 5, 5)));
        assert_eq!(read("Silver.Harbor.S01E05-265.mkv"), Some((Some(1), 5, 5)));
        assert_eq!(read("Silver.Harbor.S01E01-S02E24.1080p"), None);
        assert_eq!(read("Silver.Harbor.S01E10-S02E05.1080p"), None);
        assert_eq!(
            file_episode(&named("Silver.Harbor.S01E01-S02E24.1080p\nSilver.Harbor.S02E14.1080p.mkv"))
                .map(|f| (f.season, f.from, f.to)),
            Some((Some(2), 14, 14))
        );

        // Ep-only ranges (E01-E12, E01-12, Ep01~Ep12) and year/res rejection on range end.
        assert_eq!(read("Silver.Harbor.E01-E12.1080p"), Some((None, 1, 12)));
        assert_eq!(read("Silver.Harbor.E01-12.1080p"), Some((None, 1, 12)));
        assert_eq!(read("Silver.Harbor.Ep01~Ep12.1080p"), Some((None, 1, 12)));
        assert_eq!(read("Silver.Harbor.E05-2024.1080p"), Some((None, 5, 5)));
        assert_eq!(read("Silver.Harbor.E05-720.mkv"), Some((None, 5, 5)));

        // DASH skipping years, resolution/codec numbers, and spaced season-episode.
        assert_eq!(read("Silver Harbor - 2024 - 06 (1080p)"), Some((None, 6, 6)));
        assert_eq!(read("Silver Harbor - 2024 E06 (1080p)"), Some((None, 6, 6)));
        assert_eq!(read("Silver Harbor - 2 - 05 (1080p)"), Some((Some(2), 5, 5)));
        assert_eq!(read("[GrpA] Silver Harbor - 01 - 12 (1080p)"), Some((None, 1, 12)));
        assert_eq!(read("[GrpA] Silver Harbor - 13 - 24 (1080p)"), Some((None, 13, 24)));
        assert_eq!(read("Silver Harbor - 1080 [x265]"), None);
        assert_eq!(read("Silver Harbor - 720 (HD)"), None);
        assert_eq!(read("Silver Harbor - 264 [HEVC]"), None);

        // Ep-06, E-06, Show_-_06, dot-separated anime absolute numbers.
        assert_eq!(read("Silver Harbor Ep-06 1080p"), Some((None, 6, 6)));
        assert_eq!(read("Silver Harbor E-06 1080p"), Some((None, 6, 6)));
        assert_eq!(read("[GrpA] Silver_Harbor_-_06.mkv"), Some((None, 6, 6)));
        assert_eq!(read("Silver.Harbor.324.1080p.WEB.x264"), Some((None, 324, 324)));
        assert_eq!(read("Silver.Harbor.1089.1080p.WEB.x264"), Some((None, 1089, 1089)));
        assert_eq!(read("Silver.Harbor.E2024.1080p"), None);

        // Wrong-season-only packs vs same-season and multi-season packs.
        let s1e5 = want(&["tt0000001:1:5"], &[]);
        assert_eq!(wrong_season_pack(&named("Silver.Harbor.S04.1080p.WEB-DL"), &s1e5).as_deref(), Some("Season 4"));
        assert_eq!(wrong_season_pack(&named("Silver Harbor Season 4 Complete"), &s1e5).as_deref(), Some("Season 4"));
        assert_eq!(wrong_season_pack(&named("Silver.Harbor.S01.1080p.WEB-DL"), &s1e5), None);
        assert_eq!(wrong_season_pack(&named("Silver.Harbor.S01-S04.Complete.1080p"), &s1e5), None);
        assert_eq!(
            wrong_season_pack(&named("Silver.Harbor.S02-S04.Complete.1080p"), &s1e5).as_deref(),
            Some("Seasons 2–4")
        );
        assert_eq!(wrong_season_pack(&named("Silver.Harbor.S01E01-S02E24.1080p"), &s1e5), None);
        assert_eq!(
            wrong_season_pack(&named("Silver.Harbor.S02E01-S03E24.1080p"), &s1e5).as_deref(),
            Some("Seasons 2–3")
        );
    }

    #[test]
    fn utf8_emoji_lines_and_empty_wanted_names_never_panic() {
        // C1 regression: multi-byte emoji/CJK/Cyrillic lines checked by `looks_like_video_file` must not panic.
        for title in [
            "Silver.Harbor.S01.1080p\n💾 60 GB 🇮🇹 / 🇬🇧",
            "Silver.Harbor.S01.1080p\n👤 85 💾 1.4 GB 🇬🇧",
            "Silver Harbor - 05\n💾 1.4 GB 🔥",
            "Silver.Harbor.S01\n日本語テスト⚙️",
            "Silver.Harbor.S01\nКириллица тест",
        ] {
            let _ = file_episode(&named(title));
        }

        // C12 regression: an empty entry inside `WantedEpisode.names` must not panic `windows(0)`.
        let mut w = want(&["tt0000001:2:5", "kitsu:12:5"], &[17]);
        w.names.push(Vec::new());
        w.names.push(vec!["northern".into(), "arc".into()]);
        assert_eq!(
            file_episode_for(&named("[GrpA] Silver Harbor Northern Arc - 05 (1080p)"), &w).map(|f| f.titled),
            Some(true)
        );
        assert_eq!(
            file_episode_for(&named("[GrpA] Silver Harbor 日本語 - 05 (1080p)"), &w).map(|f| f.titled),
            Some(false)
        );
    }
}
