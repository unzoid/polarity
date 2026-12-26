//! Whether a file is of the title that is wanted, told by the name in front of its season, year or quality.
//! Add-ons answer with spin-offs and with other shows of the same episode number. The rules began as those of
//! `src/lib/playback/titleMatch.ts`. Files numbered through all seasons and second names in brackets pass here too.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use polar_addon::RankedStream;
use polar_index::fold_latin_to_ascii;
use regex::Regex;

/// The title sources are looked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WantedTitle {
    /// Every name it is known by.
    pub names: Vec<String>,
    /// What it is called in other countries.
    pub other_names: Vec<String>,
    pub episode_title: Option<String>,
    pub original_language: Option<String>,
    pub is_series: bool,
    pub is_anime: bool,
}

const STOP_WORDS: &[&str] = &[
    "the", "a", "an", "of", "and", "in", "on", "at", "to", "for", "with", "by", "from", "de", "la", "le", "les", "el",
    "los", "las", "der", "die", "das",
];
const COUNTRY_TAGS: &[&str] = &["us", "uk", "au", "ca", "nz", "jp", "kr", "fr", "de"];
const SEQUEL_TOKENS: &[&str] = &["2", "3", "4", "5", "6", "7", "8", "9", "ii", "iii", "iv", "v", "vi"];
const SEASON_WORDS: &[&str] = &[
    "final", "season", "seasons", "part", "pt", "cour", "arc", "chapter", "chapters", "ii", "iii", "iv", "v", "2nd",
    "3rd", "4th", "5th", "6th", "7th", "8th", "tv", "1", "2", "3", "4", "5",
];
const VIDEO_EXTENSIONS: &[&str] = &[".mkv", ".mp4", ".avi", ".ts", ".m2ts", ".webm", ".mov", ".m4v", ".iso"];
/// Lines that begin with one of these tell sizes and the like.
const STAT_MARKS: &[char] = &['👤', '💾', '🔎', '⚙', '📹', '🔊', '⭐', '🏷', '🌎', '🌍', '🌏'];

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is fixed")
}

/// Where the name of a release ends: its episode, season, quality or codec.
static PRIMARY_CUT: LazyLock<Regex> = LazyLock::new(|| {
    regex(concat!(
        r"(?i)(?:^|[\s._\-\[(])(?:",
        r"s\d{1,2}[\s._-]?ep?\d{1,4}(?:v\d)?\b|",
        r"s\d{1,2}\s*[-~]\s*s?\d{1,2}\b|",
        r"s\d{1,2}(?:$|[\s._\-\])])|",
        r"\d{1,2}x\d{2,3}\b|",
        r"\d{1,2}(?:st|nd|rd|th)?[\s._-]*(?:season|temporada|saison|staffel|stagione|sezon|сезон)\b|",
        r"(?:the[\s._-]+)?final[\s._-]+(?:season|chapters?|arc)\b|",
        r"(?:season|temporada|saison|staffel|stagione|sezon|сезон|complete|integrale|intégrale)(?:$|[\s._\-\]):])|",
        r"(?:episode|ep)[\s._-]*\d{1,4}\b|",
        r"(?:2160p|1440p|1080[pi]|720p|576p|480p|360p|4k[a-z]*\d{0,4}|(?:bdr?|m|webrip)(?:720|1080|2160)|uhd|",
        r"web[\s._-]?(?:dl|rip)|blu[\s._-]?ray|bdrip|brrip|bdremux|remux|hdtv|dvdrip|hdrip|hdcam|camrip|telesync|hdts|",
        r"amzn|hmax|dsnp|atvp|pcok|hulu|itunes|",
        r"x264|x265|h\.?264|h\.?265|hevc|avc|av1|xvid|divx|10[\s._-]?bit|hdr10\+?|hdr|dovi|dv|ddp?\d|aac|ac3|eac3|",
        r"dts(?:[\s._-]?hd|[:\-. ]?x)?|truehd|atmos|flac|opus|",
        r"multi(?:[\s._-]?audio|[\s._-]?subs?)?|dual[\s._-]?audio|dubbed|dublado|proper|repack|internal|extended|",
        r"unrated|theatrical|remastered|imax|directors?[\s._-]?cut|final[\s._-]?cut|special[\s._-]?edition|uncut|",
        r"open[\s._-]?matte|swesub|engsub|vostfr|truefrench|lektor|castellano|latino|web)(?:$|[\s._\-\])])",
        r")|\s+-\s+\d{1,4}(?:v\d)?(?:\s|$|[\[(])",
    ))
});
static YEAR_CUT: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:^|[\s._\-\[(])(?:19|20)\d{2}(?:$|[\s._\-\])])"));
static SERIES_CUT: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)(?:^|[\s._\-\[(])(?:(?:19|20)\d{2}(?:$|[\s._\-\])])|(?:part|pt\.?|cour)\s*(?:\d+|[ivx]+)\b)")
});
/// The address of a site in front of the name.
static SITE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^www[\s.][\w-]+[\s.]\w{2,6}[\s.]*-[\s.]*"));
/// `[Group] Show - 03`.
static FANSUB_CUE: LazyLock<Regex> = LazyLock::new(|| regex(r"^[\[【]|\s+-\s+\d{1,4}(?:v\d)?(?:\s|$|[\[(])"));

fn is_delimiter(c: char) -> bool {
    c.is_whitespace() || matches!(c, '.' | '_' | '-' | '[' | '(')
}

fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic() || c.is_alphabetic() && matches!(c, '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}')
}

fn is_number(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_digit())
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Script {
    Latin,
    Other,
    Neutral,
}

impl Script {
    fn of(text: &str) -> Self {
        if text.chars().any(is_latin) {
            Self::Latin
        } else if text.chars().any(char::is_alphabetic) {
            Self::Other
        } else {
            Self::Neutral
        }
    }
}

/// `A.R.C.H.` as `ARCH`.
fn join_initials(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let is_start = at == 0 || matches!(chars[at - 1], '.' | '_' | '-') || chars[at - 1].is_whitespace();
        let mut end = at;
        while is_start && end + 1 < chars.len() && chars[end].is_ascii_alphabetic() && chars[end + 1] == '.' {
            end += 2;
        }
        let ends_there = chars.get(end).is_none_or(|c| c.is_whitespace() || matches!(c, '.' | '_' | '-'));
        if end >= at + 4 && ends_there {
            out.extend(chars[at..end].iter().filter(|c| **c != '.'));
            at = end;
        } else {
            out.push(chars[at]);
            at += 1;
        }
    }
    out
}

fn tokenize(text: &str) -> Vec<String> {
    let plain = join_initials(text).replace('&', " and ").replace(['\'', '’', '`'], "");
    let plain = fold_latin_to_ascii(&plain);
    plain.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

/// Without `the`, `of` and the like, unless there is nothing else.
fn content_of(tokens: &[String]) -> Vec<String> {
    let kept: Vec<String> = tokens.iter().filter(|token| !STOP_WORDS.contains(&token.as_str())).cloned().collect();
    if kept.is_empty() {
        tokens.to_vec()
    } else {
        kept
    }
}

fn clean(raw: &str) -> String {
    let spaced = raw.replace(['.', '_'], " ");
    let trimmed = spaced.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '-' | ':' | '(' | '[' | '【'));
    trimmed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where `cut` first matches in `text` before `limit`, leaving out what is a word of the wanted title itself.
fn find_cut(text: &str, cut: &Regex, allows_start: bool, wanted: &HashSet<String>, limit: usize) -> usize {
    let mut from = 0;
    while let Some(found) = cut.find_at(text, from) {
        let first = found.as_str().chars().next().map_or(1, char::len_utf8);
        let at = found.start() + if found.as_str().starts_with(is_delimiter) { first } else { 0 };
        if at >= limit {
            break;
        }
        let word = found.as_str().trim_matches(|c: char| is_delimiter(c) || matches!(c, ']' | ')')).to_lowercase();
        if (at > 0 || allows_start) && !wanted.contains(&word) {
            return at;
        }
        from = found.start() + first;
    }
    limit
}

fn without_extension(text: &str) -> &str {
    let lower = text.to_ascii_lowercase();
    VIDEO_EXTENSIONS.iter().find(|own| lower.ends_with(**own)).map_or(text, |own| &text[..text.len() - own.len()])
}

/// Without up to four tags such as `[Group]` in front.
fn without_tags(mut text: &str) -> &str {
    for _ in 0..4 {
        let close = match text.chars().next() {
            Some('[') => ']',
            Some('(') => ')',
            Some('【') => '】',
            _ => break,
        };
        let Some((at, _)) = text.char_indices().take(50).skip(2).find(|(_, c)| *c == close) else { break };
        let rest = text[at + close.len_utf8()..].trim_start();
        if rest.is_empty() {
            break;
        }
        text = rest;
    }
    text
}

fn name_in_segment(raw: &str, is_series: bool, wanted: &HashSet<String>) -> Option<String> {
    let spaced = raw.replace('_', " ");
    let text = spaced.trim().trim_start_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '[' | '(' | '【'));
    let text = &text[SITE.find(text).map_or(0, |site| site.end())..];
    let text = without_tags(without_extension(text).trim());
    let mut cut = find_cut(text, &PRIMARY_CUT, true, wanted, text.len());
    let head = &text[..cut];
    if head.bytes().any(|b| b.is_ascii_digit()) {
        cut = find_cut(head, if is_series { &SERIES_CUT } else { &YEAR_CUT }, false, wanted, cut);
    }
    let mut name = clean(&text[..cut]);
    // `Show US` and `Film 2010` are `Show` and `Film`.
    while let Some((before, last)) = name.rsplit_once(' ') {
        let tail = last.trim_matches(['(', ')', '[', ']']).to_lowercase();
        let is_year = tail.len() == 4 && tail.bytes().all(|b| b.is_ascii_digit()) && matches!(&tail[..2], "19" | "20");
        if !(is_year || COUNTRY_TAGS.contains(&tail.as_str())) || wanted.contains(&tail) {
            break;
        }
        name = clean(before);
    }
    let is_name = name.chars().any(char::is_alphabetic) || wanted.contains(&name.to_lowercase());
    (is_name && !name.is_empty()).then_some(name)
}

/// The name in front of everything a release says about itself.
fn name_in(raw: &str, is_series: bool, wanted: &HashSet<String>) -> Option<String> {
    if raw.contains(['/', '\\']) && !raw.contains(" / ") {
        return raw.rsplit(['/', '\\']).find_map(|segment| name_in_segment(segment, is_series, wanted));
    }
    name_in_segment(raw, is_series, wanted)
}

/// `Имя / Name` has a name on each side, and `Name (Other Name)` one in brackets.
fn names_in(line: &str, is_series: bool, wanted: &HashSet<String>) -> Vec<String> {
    let parts = line.split(" / ").flat_map(|part| part.split(" | "));
    let whole = parts.filter_map(|part| name_in(part, is_series, wanted));
    whole
        .flat_map(|name| {
            let inner =
                name.split(['(', ')', '[', ']']).map(clean).filter(|part| part.chars().any(char::is_alphabetic));
            let mut inner: Vec<_> = if name.contains(['(', '[']) { inner.collect() } else { Vec::new() };
            // `Имя Name` is the same in two scripts.
            let latin = |word: &&str| !word.chars().any(|c| c.is_alphabetic() && !is_latin(c));
            let words: Vec<_> = name.split(' ').filter(latin).collect();
            if words.len() < name.split(' ').count() && Script::of(&name) == Script::Latin {
                inner.push(words.join(" "));
            }
            std::iter::once(name).chain(inner)
        })
        .collect()
}

fn names_in_rows(ranked: &RankedStream, is_series: bool, wanted: &HashSet<String>) -> Vec<String> {
    let texts = [&ranked.stream.title, &ranked.stream.description];
    let lines = texts.into_iter().flatten().flat_map(|text| {
        text.lines().map(str::trim).filter(|line| !line.is_empty()).take(2).filter(|line| !line.starts_with(STAT_MARKS))
    });
    lines.flat_map(|line| names_in(line, is_series, wanted)).collect()
}

/// One of the names of the wanted title.
struct Variant {
    all: String,
    content: Vec<String>,
    joined: String,
    initials: [String; 2],
    sequels: Vec<String>,
    script: Script,
    /// It is only this name as it is written, and not one much like it.
    is_exact: bool,
}

impl Variant {
    fn new(name: &str) -> Option<(Self, Vec<String>)> {
        let tokens = tokenize(name);
        if tokens.is_empty() {
            return None;
        }
        let content = content_of(&tokens);
        let initials = |words: &[String]| words.iter().filter_map(|word| word.chars().next()).collect::<String>();
        let variant = Self {
            all: tokens.concat(),
            joined: content.concat(),
            initials: [initials(&tokens), initials(&content)],
            sequels: tokens.iter().filter(|token| SEQUEL_TOKENS.contains(&token.as_str())).cloned().collect(),
            script: Script::of(name),
            is_exact: false,
            content,
        };
        Some((variant, tokens))
    }
}

struct Wanted {
    variants: Vec<Variant>,
    words: HashSet<String>,
    scripts: HashSet<Script>,
    episode: HashSet<String>,
    is_series: bool,
}

impl Wanted {
    fn new(title: &WantedTitle) -> Self {
        let episode = title.episode_title.as_deref().map(|name| content_of(&tokenize(name))).unwrap_or_default();
        let mut own = Self {
            variants: Vec::new(),
            words: HashSet::new(),
            scripts: HashSet::new(),
            episode: episode.into_iter().collect(),
            is_series: title.is_series,
        };
        for name in &title.names {
            own.add(name);
            if let Some((before, _)) = name.trim_end().strip_suffix(')').and_then(|rest| rest.rsplit_once('(')) {
                own.add(before);
            }
            if let Some((left, right)) = name.split_once(':') {
                own.add(left);
                let words = content_of(&tokenize(right));
                if words.len() >= 2 || words.iter().any(|word| word.chars().count() >= 5) {
                    own.add(right);
                }
            }
        }
        // They only tell that a file is the wanted one, so nothing else is read by them.
        for (variant, _) in title.other_names.iter().filter_map(|name| Variant::new(name)) {
            if own.variants.iter().all(|known| known.all != variant.all) {
                own.variants.push(Variant { is_exact: true, ..variant });
            }
        }
        own
    }

    fn add(&mut self, name: &str) {
        let Some((variant, tokens)) = Variant::new(name) else { return };
        if self.variants.iter().all(|known| known.all != variant.all) {
            self.words.extend(tokens);
            self.scripts.insert(variant.script);
            self.variants.push(variant);
        }
    }

    fn compare(&self, name: &str) -> Likeness {
        let (tokens, script) = (tokenize(name), Script::of(name));
        let is_foreign =
            script != Script::Neutral && !self.scripts.contains(&Script::Neutral) && !self.scripts.contains(&script);
        if tokens.is_empty() || is_foreign {
            return Likeness::Unknown;
        }
        let content = content_of(&tokens);
        // Episodes of a show may only have a number, which can go through all seasons.
        let numbers = content.iter().rev().take_while(|word| self.is_series && is_number(word)).count();
        let plain = &content[..content.len() - numbers.min(content.len() - 1)];
        let (joined, all) = (content.concat(), tokens.concat());
        let mut is_spinoff = false;
        for own in &self.variants {
            if script != Script::Neutral && own.script != Script::Neutral && script != own.script {
                continue;
            }
            let is_short = !own.is_exact
                && tokens.len() == 1
                && own.initials.iter().any(|initials| initials.chars().count() >= 2 && *initials == tokens[0]);
            if joined == own.joined || all == own.all || is_short || plain == own.content {
                return Likeness::Same;
            }
            if own.sequels.iter().any(|number| !tokens.contains(number)) {
                continue;
            }
            if content.len() > own.content.len() && content.starts_with(&own.content) {
                // `Show 112 Name of the episode` has its number in all seasons.
                if self.is_series && is_number(&content[own.content.len()]) {
                    return Likeness::Same;
                }
                let is_allowed = |word: &String| {
                    self.episode.contains(word)
                        || self.is_series && (SEASON_WORDS.contains(&word.as_str()) || is_number(word))
                };
                if content[own.content.len()..].iter().all(is_allowed) {
                    return Likeness::Same;
                }
                is_spinoff = true;
                continue;
            }
            if own.content.len() >= 2 && !own.is_exact {
                let shared = content.iter().filter(|word| own.content.contains(word)).count();
                let (own_count, extra) =
                    (own.content.iter().collect::<HashSet<_>>().len(), content.len().saturating_sub(shared));
                let is_most = shared >= 2 && 2 * shared >= own_count + extra;
                let is_nearly =
                    own.content.len() >= 3 && shared as f64 / own.content.len() as f64 >= 0.67 && extra <= 1;
                if is_most || is_nearly {
                    return Likeness::Same;
                }
            }
        }
        // `02 - Name of the episode` says nothing about the show.
        let is_episode = |word: &String| {
            self.episode.contains(word) || is_number(word.strip_prefix("ep").or(word.strip_prefix('e')).unwrap_or(word))
        };
        match is_spinoff {
            true => Likeness::Spinoff,
            false if self.is_series && content.iter().all(is_episode) => Likeness::Unknown,
            false => Likeness::Other(plain.join(" ")),
        }
    }

    /// The words of a name that is the one of another title.
    fn other(&self, name: &str) -> Option<String> {
        match self.compare(name) {
            Likeness::Other(words) => Some(words),
            _ => None,
        }
    }

    /// What the first of `names` that says anything makes of a file, with that name.
    fn decide(&self, names: &[String]) -> Option<(Likeness, String)> {
        let mut best: Option<(Likeness, String)> = None;
        for name in names {
            match self.compare(name) {
                Likeness::Same => return Some((Likeness::Same, name.clone())),
                Likeness::Unknown => {}
                Likeness::Spinoff if !matches!(best, Some((Likeness::Spinoff, _))) => {
                    best = Some((Likeness::Spinoff, name.clone()));
                }
                found => best = best.or_else(|| Some((found, name.clone()))),
            }
        }
        best
    }
}

#[derive(Clone, PartialEq)]
enum Likeness {
    Same,
    /// It begins with the wanted title and goes on with something else.
    Spinoff,
    /// Another title, by its words.
    Other(String),
    Unknown,
}

fn file_name(ranked: &RankedStream) -> Option<&str> {
    let name = ranked.stream.behavior_hints.as_ref()?.get("filename")?.as_str()?.trim();
    (!name.is_empty()).then_some(name)
}

/// What each of `files` is by its names. Those in the name of the file count before those in its rows.
fn read(files: &[[Vec<String>; 2]], wanted: &Wanted) -> Vec<Option<(Likeness, String)>> {
    files.iter().map(|names| names.iter().find_map(|names| wanted.decide(names))).collect()
}

/// For each of `streams` the title its name tells, if that is not the wanted one.
pub fn wrong_titles(streams: &[RankedStream], title: &WantedTitle) -> Vec<Option<String>> {
    let mut wanted = Wanted::new(title);
    let files: Vec<_> = streams
        .iter()
        .map(|ranked| {
            let of_file = file_name(ranked).map(|name| names_in(name, title.is_series, &wanted.words));
            [of_file.unwrap_or_default(), names_in_rows(ranked, title.is_series, &wanted.words)]
        })
        .collect();
    let told = read(&files, &wanted);
    let is_known = |(ranked, told): (&RankedStream, &Option<(Likeness, String)>)| {
        !ranked.other_episode && matches!(told, Some((Likeness::Same, _)))
    };
    if !streams.iter().zip(&told).any(is_known) {
        // Nobody calls it what we do, so the names say nothing.
        return vec![None; streams.len()];
    }
    let mut others: HashMap<String, (usize, bool)> = HashMap::new();
    for ((ranked, names), told) in streams.iter().zip(&files).zip(&told) {
        if !matches!(told, Some((Likeness::Other(_), _))) {
            continue;
        }
        let sample = file_name(ranked).or(ranked.stream.title.as_deref()).or(ranked.stream.description.as_deref());
        let is_fansub = sample.is_some_and(|sample| FANSUB_CUE.is_match(sample.trim()));
        let names: HashSet<_> = names.iter().flatten().filter_map(|name| wanted.other(name)).collect();
        for words in names {
            let other = others.entry(words).or_default();
            *other = (other.0 + 1, other.1 || is_fansub);
        }
    }
    let language = title.original_language.as_deref().unwrap_or_default().to_lowercase();
    let is_foreign = title.is_anime
        || wanted.scripts.contains(&Script::Other)
        || !language.is_empty() && !language.starts_with("en");
    // Many files that agree on a name we do not know have the one of another country. What goes on after such a name
    // is a spin-off again. A few of many are those of another show.
    let enough = (streams.len() / 20).max(2);
    let mut names: Vec<_> = others
        .into_iter()
        .filter(|(_, (count, is_fansub))| *count >= enough && (is_foreign || language.is_empty() && *is_fansub))
        .map(|(words, (count, _))| (std::cmp::Reverse(count), words.len(), words))
        .collect();
    names.sort_unstable();
    for (.., words) in names {
        if wanted.compare(&words) != Likeness::Spinoff {
            wanted.add(&words);
        }
    }
    let is_wrong = |told: &Likeness| matches!(told, Likeness::Spinoff | Likeness::Other(_));
    read(&files, &wanted)
        .into_iter()
        .map(|told| told.filter(|(told, _)| is_wrong(told)).map(|(_, name)| name))
        .collect()
}

#[cfg(test)]
mod tests {
    use polar_addon::Stream;

    use super::*;

    fn file(name: &str) -> RankedStream {
        let stream = Stream {
            url: Some("https://media.example.com/film.mkv".into()),
            behavior_hints: Some(serde_json::json!({ "filename": name })),
            ..Stream::default()
        };
        polar_addon::rank::rank_streams([("Open Addon".to_owned(), stream)]).remove(0)
    }

    fn row(title: &str) -> RankedStream {
        let stream = Stream {
            url: Some("https://media.example.com/film.mkv".into()),
            title: Some(title.into()),
            ..Stream::default()
        };
        polar_addon::rank::rank_streams([("Open Addon".to_owned(), stream)]).remove(0)
    }

    fn show(names: &[&str], language: &str) -> WantedTitle {
        WantedTitle {
            names: names.iter().map(|name| (*name).to_owned()).collect(),
            original_language: (!language.is_empty()).then(|| language.to_owned()),
            is_series: true,
            ..WantedTitle::default()
        }
    }

    fn wrong(files: &[RankedStream], title: &WantedTitle) -> Vec<Option<String>> {
        wrong_titles(files, title)
    }

    #[test]
    fn the_name_stands_in_front_of_what_a_release_says() {
        let words = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<HashSet<_>>();
        for (raw, is_series, wanted, name) in [
            ("COBALT.S01E03 [1080p.WEB-DL.H265.EAC3-FT][ENG-Lektor PL].mkv", true, words(&[]), Some("COBALT")),
            ("Silver.Harbor.S01E03.Glass.Bridge.1080p.WEB-DL.H.264-GROUP.mkv", true, words(&[]), Some("Silver Harbor")),
            ("Silver Harbor (2010) - S01E03 - Glass Bridge (1080p x265).mkv", true, words(&[]), Some("Silver Harbor")),
            ("Silver Harbor (2010) Season 1-7 S01-S07 (1080p x265)", true, words(&[]), Some("Silver Harbor")),
            ("Silver Harbor: 1 Temporada (2010) : Dublado 720p", true, words(&[]), Some("Silver Harbor")),
            ("Season 1/Silver Harbor - S01E03 - Glass Bridge (1080p).mkv", true, words(&[]), Some("Silver Harbor")),
            ("[SubsGroup] Silver Harbor - 03 (1080p) [ABCDEF12].mkv", true, words(&[]), Some("Silver Harbor")),
            ("📄 Silver.Harbor.US.S01E03.1080p.mkv", true, words(&[]), Some("Silver Harbor")),
            ("[SubsGroup] Silver Harbor - S01E03v2 [1080p].mkv", true, words(&[]), Some("Silver Harbor")),
            ("S01E03.1080p.WEB-DL.mkv", true, words(&[]), None),
            ("Silver.Harbor.4Kremux2160.example.mkv", false, words(&[]), Some("Silver Harbor")),
            ("Silver Harbor BDR1080 example.mkv", false, words(&[]), Some("Silver Harbor")),
            ("Velvet.Web.2024.1080p.WEB-DL.mkv", false, words(&["velvet", "web"]), Some("Velvet Web")),
            (
                "Harbor.Runner.2049.2017.2160p.BluRay.mkv",
                false,
                words(&["harbor", "runner", "2049"]),
                Some("Harbor Runner 2049"),
            ),
            ("1927.2029.1080p.BluRay.x264.mkv", false, words(&["1927"]), Some("1927")),
        ] {
            assert_eq!(name_in(raw, is_series, &wanted).as_deref(), name, "{raw}");
        }
    }

    #[test]
    fn other_shows_and_spinoffs_are_told_apart() {
        let files = [
            file("COBALT.S01E03 [1080p.WEB-DL.H265.EAC3-FT][ENG-Lektor PL].mkv"),
            file("Silver.Harbor.Dark.Tide.S01E03.2160p.MAX.WEB-DL.DV.HDR.H.265-GRP.mkv"),
            file("Silver.Harbor.The.Keepers.S01E03.1080p.WEB-DL.H.264-GRP.mkv"),
            file("Silver.Harbor.S01E03.Glass.Bridge.1080p.WEB-DL.H.264-GRP.mkv"),
            file("Silver Harbor (2010) - S01E03 - Glass Bridge (1080p AMZN WEB-DL x265).mkv"),
        ];
        let told = wrong(&files, &show(&["Silver Harbor"], "en"));
        let told: Vec<_> = told.iter().map(Option::as_deref).collect();
        assert_eq!(
            told,
            [Some("COBALT"), Some("Silver Harbor Dark Tide"), Some("Silver Harbor The Keepers"), None, None]
        );
    }

    #[test]
    fn short_names_other_scripts_and_no_names_are_let_through() {
        let title =
            WantedTitle { episode_title: Some("Glass Bridge".into()), ..show(&["Paper & Ink", "A.R.C.H."], "en") };
        let files = [
            file("Paper.and.Ink.S01E03.1080p.mkv"),
            file("PI.S01E03.1080p.mkv"),
            file("ARCH.S01E03.1080p.mkv"),
            file("Paper.and.Ink.Glass.Bridge.S01E03.1080p.mkv"),
            file("Серебряная.гавань.S01E03.1080p.mkv"),
            row("Серебряная гавань / Paper & Ink [S01] 1080p"),
            file("S01E03.1080p.WEB-DL.mkv"),
            row("1080p Direct"),
        ];
        assert_eq!(wrong(&files, &title), vec![None; files.len()]);
    }

    #[test]
    fn a_name_many_files_share_may_be_that_of_another_country() {
        let mut files = vec![file("Skyward.Lantern.S01E03.1080p.mkv"), file("COBALT.S01E03.1080p.mkv")];
        files.extend((1..5).map(|group| file(&format!("[Group{group}] Sora no Akari - 03 (1080p).mkv"))));
        let told = wrong(&files, &show(&["Skyward Lantern"], "ja"));
        assert_eq!(told[1].as_deref(), Some("COBALT"));
        assert!(told.iter().enumerate().all(|(at, told)| at == 1 || told.is_none()));

        let unknown = [file("[A] Romaji Show - 03 (1080p).mkv"), file("[B] Romaji Show - 03 (1080p).mkv")];
        assert_eq!(wrong(&unknown, &show(&["Local Title"], "ja")), [None, None], "nobody uses our name");
    }

    #[test]
    fn what_goes_on_after_the_name_of_another_country_is_a_spinoff() {
        let mut files = vec![
            file("Skyward.Lantern.S01E03.1080p.mkv"),
            file("[A] 天空のあかり / Sora no Akari S01 - 03 [1080p].mkv"),
            file("Sora no Akari TV-1 03.mkv"),
        ];
        files.extend((1..5).map(|group| file(&format!("[Group{group}] Sora no Akari - 03 (1080p).mkv"))));
        let at = files.len();
        files.extend((1..3).map(|group| file(&format!("[Group{group}] Sora no Akari Junior High - 03 (1080p).mkv"))));
        let told = wrong(&files, &show(&["Skyward Lantern", "空のあかり"], "ja"));
        assert_eq!(told[..at], vec![None; at]);
        assert!(told[at..].iter().all(Option::is_some), "{told:?}");
    }

    #[test]
    fn names_of_other_countries_are_those_of_the_title() {
        let other_names = ["Silver Harbor: Part One", "Porto de Prata", "Серебряная гавань"];
        let title = WantedTitle {
            other_names: other_names.map(str::to_owned).into(),
            is_series: false,
            ..show(&["Silver Harbor"], "en")
        };
        let files = [
            file("Silver.Harbor.2021.1080p.mkv"),
            file("Silver.Harbor.Part.One.2021.2160p.mkv"),
            file("Porto.de.Prata.2021.1080p.DUBLADO.mkv"),
            file("Серебряная гавань (2021) 1080p.mkv"),
            file("Silver.Harbor.Part.Two.2024.2160p.mkv"),
            file("Porto.de.Pedra.2021.1080p.DUBLADO.mkv"),
        ];
        let told: Vec<_> = wrong(&files, &title).iter().map(Option::is_some).collect();
        assert_eq!(told, [false, false, false, false, true, true]);
    }

    #[test]
    fn a_few_of_many_files_are_those_of_another_show() {
        let mut files: Vec<_> = (0..60).map(|at| file(&format!("Casa.de.Vidro.S01E01.{at}.1080p.mkv"))).collect();
        files.extend([1080, 720].map(|lines| file(&format!("Casa.di.Pietra.S01E01.{lines}p.mkv"))));
        let told = wrong(&files, &show(&["Glass House", "Casa de Vidro"], "es"));
        assert_eq!(told.iter().filter(|told| told.is_some()).count(), 2);
    }

    #[test]
    fn a_file_may_only_have_the_name_of_its_episode() {
        let title = WantedTitle { episode_title: Some("Like a Bridge".into()), ..show(&["Silver Harbor"], "ja") };
        let files = [
            file("Silver.Harbor.Episode.03.Like.A.Bridge.1080p.Jap.DTS.HD.MA.mkv"),
            file("03 - Like a Bridge.mkv"),
            file("E03 Like A Bridge.mp4"),
            file("Silver Harbor 112 Like the Tide.mkv"),
        ];
        assert_eq!(wrong(&files, &title), vec![None; files.len()]);
    }

    #[test]
    fn files_of_a_show_are_named_in_many_ways() {
        let files = [
            file("Silver.Harbor.S01E03.1080p.mkv"),
            file("[SubsGroup] Silver Harbor 111 [1CC96E1D].mkv"),
            file("Silver_Harbor_Ep03_(19480EAB).mkv"),
            file("Silver Harbor S01EP03 Glass Bridge.mkv"),
            file("Silver Harbor (Gin no Minato) - 03.mkv"),
            file("[Group] Gin no Minato (Silver Harbor) 1-25.mkv"),
            file("www.example.org - Silver.Harbor.S01E03.1080p.mkv"),
            file("www.example.org.-.Silver.Harbor.S01E03.1080p.mkv"),
            file("銀の港 Silver Harbor S01E03 1080p.mkv"),
        ];
        assert_eq!(wrong(&files, &show(&["Silver Harbor"], "ja")), vec![None; files.len()]);
        let others = [
            file("Silver.Harbor.S01E03.1080p.mkv"),
            file("Silver Harbor - Junior High - 03.mkv"),
            file("Silver Harbor OAD - 03.mkv"),
        ];
        let told = wrong(&others, &show(&["Silver Harbor"], "ja"));
        assert!(told[0].is_none() && told[1].is_some() && told[2].is_some(), "{told:?}");
    }

    #[test]
    fn a_sequel_is_another_film() {
        let film = |name: &str| WantedTitle { is_series: false, ..show(&[name], "en") };
        let files = [file("Glass.Coast.2025.1080p.BluRay.mkv"), file("Glass.Coast.2.2028.1080p.BluRay.mkv")];
        assert_eq!(wrong(&files, &film("Glass Coast")), [None, Some("Glass Coast 2".into())]);
        assert_eq!(wrong(&files, &film("Glass Coast 2")), [Some("Glass Coast".into()), None]);
    }
}
