//! Turn free-text stream rows ("Addon\n4k HDR", "Movie.2160p.WEB-DL 💾 12.4 GB") into
//! structured quality, so the UI can show *one* good default and a tidy grouped
//! list instead of a wall of emoji. Which source is the best match is the app's
//! to say (src/lib/playback/bestMatch.ts, #230): it knows the screen, the
//! connection and what played before. Here sources only come in a plain order.

use std::sync::LazyLock;

use regex::{Regex, RegexSet};
use serde::Serialize;

use crate::episode::{file_episode_for, WantedEpisode};
use crate::types::Stream;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StreamQuality {
    /// Vertical resolution: 2160, 1080, 720, 480 — `None` if unknown.
    pub resolution: Option<u16>,
    pub hdr: bool,
    /// Dynamic HDR10+ metadata (scored above static HDR10 and safe as a fallback layer for DV).
    pub hdr10_plus: bool,
    pub dolby_vision: bool,
    pub codec: Option<&'static str>,
    pub size_bytes: Option<u64>,
    /// CAM / telesync rips.
    pub low_quality_source: bool,
    /// A link the player can open as is.
    pub direct: bool,
    /// Audio languages the row mentions (ISO 639-1, plus "multi"), from flags
    /// and words like "ITA" or "LATINO". Empty when it says nothing.
    pub languages: Vec<&'static str>,
    /// Release details worth filtering on: "Remux", "Atmos", "HDR10+", "10-bit"…
    pub tags: Vec<&'static str>,
    /// Who made the file: the group named in the release ("[Group] Show - 01",
    /// "Movie.2024.1080p.WEB-DL-GROUP").
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedStream {
    pub stream: Stream,
    pub addon: String,
    pub quality: StreamQuality,
    /// Short human label, e.g. "4K · HDR · 12.4 GB".
    pub label: String,
    /// The id the add-on was asked by (`tt…:1:5`, `kitsu:12:5`): which request brought this source.
    pub request_id: Option<String>,
    /// What the file's name says it is ("Season 1, Episode 5", "Episode 5"), when it says.
    pub file_episode: Option<String>,
    /// The file names another episode than the one asked for: listed last, never picked by itself.
    pub other_episode: bool,
}

static RES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(2160p|4k|uhd|1440p|1080p|720p|576p|480p)\b").unwrap());
static SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(\d+(?:[.,]\d+)?)\s?(TB|GB|MB)\b").unwrap());
static HDR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bHDR(10\+?)?\b").unwrap());
static HDR10_PLUS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bHDR10(?:\+|plus)").unwrap());
static DV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(DV|DoVi|Dolby\s?Vision)\b").unwrap());
static CAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(CAM|CAMRIP|HDCAM|TS|TELESYNC|HDTS|TC)\b").unwrap());

pub fn parse_quality(stream: &Stream) -> StreamQuality {
    // The file's name (`behaviorHints.filename`) says what the rows may leave out.
    let text = [stream.name.as_deref(), stream.title.as_deref(), stream.description.as_deref(), file_name(stream)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");

    let resolution = RES.captures(&text).map(|c| match c[1].to_ascii_lowercase().as_str() {
        "2160p" | "4k" | "uhd" => 2160,
        "1440p" => 1440,
        "1080p" => 1080,
        "720p" => 720,
        "576p" => 576,
        _ => 480,
    });

    // The add-on's exact size (`behaviorHints.videoSize`) before the rounded one in its text.
    let size_bytes = video_size(stream).or_else(|| {
        SIZE.captures(&text).and_then(|c| {
            let n: f64 = c[1].replace(',', ".").parse().ok()?;
            let unit = match c[2].to_ascii_uppercase().as_str() {
                "TB" => 1e12,
                "GB" => 1e9,
                _ => 1e6,
            };
            Some((n * unit) as u64)
        })
    });

    let lower = text.to_ascii_lowercase();
    let codec = if lower.contains("av2") {
        Some("AV2")
    } else if lower.contains("av1") {
        Some("AV1")
    } else if ["hevc", "x265", "h265", "h.265"].iter().any(|c| lower.contains(c)) {
        Some("HEVC")
    } else if ["x264", "h264", "h.264", "avc"].iter().any(|c| lower.contains(c)) {
        Some("H.264")
    } else {
        None
    };

    let hdr10_plus = HDR10_PLUS.is_match(&text);
    StreamQuality {
        resolution,
        hdr: hdr10_plus || HDR.is_match(&text),
        hdr10_plus,
        dolby_vision: DV.is_match(&text),
        codec,
        size_bytes,
        low_quality_source: CAM.is_match(&text),
        direct: stream.url.is_some(),
        languages: languages(&text),
        tags: TAG_SET.matches(&text).into_iter().map(|i| TAGS[i].0).collect(),
        source: release_source(stream),
    }
}

/// `behaviorHints.filename`: the video file's name, when the add-on knows it.
fn file_name(stream: &Stream) -> Option<&str> {
    let name = stream.behavior_hints.as_ref()?.get("filename")?.as_str()?.trim();
    (!name.is_empty()).then_some(name)
}

/// `behaviorHints.videoSize`: the video file's size in bytes, when the add-on knows it.
fn video_size(stream: &Stream) -> Option<u64> {
    stream.behavior_hints.as_ref()?.get("videoSize")?.as_u64().filter(|n| *n > 0)
}

/// "[Group] Show - 01 (1080p).mkv": anime groups lead in brackets.
static GROUP_LEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[([^\]\[]{2,24})\]").unwrap());
/// "Movie.2024.1080p.WEB-DL.H.264-GROUP[tag].mkv": other groups trail a dash.
static GROUP_TAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-([A-Za-z0-9][A-Za-z0-9_]{1,19})(?:\s*\[[^\]]*\])*(?:\.(?:mkv|mp4|avi|ts|m2ts|webm))?\s*$").unwrap()
});
/// Dash-words that end release names without being a group.
const NOT_GROUPS: &[&str] =
    &["DL", "RIP", "WEB", "HD", "SDR", "HDR", "X264", "X265", "H264", "H265", "AAC", "DDP", "AC3", "DTS"];

/// Who made or carried the file (see `StreamQuality::source`).
fn release_source(stream: &Stream) -> Option<String> {
    let release = [stream.title.as_deref(), stream.description.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|t| t.lines().next().map(str::trim).filter(|l| !l.is_empty()));
    // A row that only says "Film (2010)" leaves the file's name to say who made it.
    [release, file_name(stream)].into_iter().flatten().find_map(group_of)
}

fn group_of(release: &str) -> Option<String> {
    GROUP_LEAD
        .captures(release)
        .map(|c| c[1].trim().to_string())
        .filter(|g| !g.chars().all(|c| c.is_ascii_digit() || c == 'p'))
        .or_else(|| {
            GROUP_TAIL.captures(release).map(|c| c[1].to_string()).filter(|g| {
                !NOT_GROUPS.contains(&g.to_ascii_uppercase().as_str()) && !g.chars().all(|c| c.is_ascii_digit())
            })
        })
}

/// Release tags, in the order they're shown, matched together in one automaton pass.
const TAGS: &[(&str, &str)] = &[
    ("HDR10+", r"(?i)\bHDR10(\+|plus)"),
    ("Remux", r"(?i)\bremux\b"),
    ("Atmos", r"(?i)\batmos\b"),
    ("DTS:X", r"(?i)\bDTS[:\-. ]?X\b"),
    ("TrueHD", r"(?i)\btrue\s?hd\b"),
    ("DTS-HD", r"(?i)\bDTS[\-. ]?HD\b"),
    ("7.1", r"\b7[ .]1\b"),
    ("5.1", r"\b5[ .]1\b"),
    ("10-bit", r"(?i)\b10[\-. ]?bit\b"),
    ("IMAX", r"(?i)\bIMAX\b"),
    ("3D", r"(?i)\b3D\b"),
    ("BluRay", r"(?i)\b(blu[\-. ]?ray|bdrip|brrip|bd|bdremux)\b"),
    ("WEB-DL", r"(?i:\bweb[\-. ]?(dl|rip)\b)|\bWEB\b"),
];
static TAG_SET: LazyLock<RegexSet> = LazyLock::new(|| RegexSet::new(TAGS.iter().map(|(_, re)| *re)).unwrap());

/// Language codes as release names write them (whole words, any case), and
/// full language names only in the capitals scene releases use for them —
/// "The.Italian.Job" is a title, "Movie.2020.ITALIAN.1080p" is a language.
static LANG_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i:\b(multi(?:[\-. ]?audio)?|dual[\-. ]?audio|eng|ita|fre|truefrench|vff|vfq|vostfr|ger|deu|spa|esp|castellano|latino|rus|hindi|tamil|telugu|jap|kor|por|dublado|pol|tur|swe|ukr|hun|cze)\b)|\b(ENGLISH|ITALIAN|FRENCH|GERMAN|SPANISH|RUSSIAN|JAPANESE|KOREAN|CHINESE|PORTUGUESE|POLISH|TURKISH|DUTCH|SWEDISH|UKRAINIAN|ARABIC|HUNGARIAN|CZECH)\b",
    )
    .unwrap()
});

const WORD_LANGS: &str = "en:eng english|it:ita italian|fr:fre french truefrench vff vfq vostfr|de:ger german deu|\
es:spa spanish esp castellano latino|ru:rus russian|hi:hindi|ta:tamil|te:telugu|ja:jap japanese|ko:kor korean|\
zh:chi chinese|pt:por portuguese dublado|pl:pol polish|tr:tur turkish|nl:dutch|sv:swe swedish|uk:ukr ukrainian|\
ar:arabic|hu:hun hungarian|cs:cze czech";

const FLAG_LANGS: &str = "en:GB US AU CA IE NZ|it:IT|fr:FR BE|de:DE AT CH|es:ES MX AR CO CL|pt:PT BR|ru:RU|uk:UA|\
pl:PL|nl:NL|sv:SE|no:NO|da:DK|fi:FI|el:GR|tr:TR|cs:CZ|sk:SK|hu:HU|ro:RO|bg:BG|hr:HR|sr:RS|sl:SI|lt:LT|lv:LV|\
et:EE|ja:JP|ko:KR|zh:CN TW HK|hi:IN|th:TH|vi:VN|id:ID|ms:MY|ar:SA AE EG|he:IL|fa:IR";

fn lookup_lang(table: &'static str, key: &str) -> Option<&'static str> {
    table.split('|').find_map(|entry| {
        let (lang, keys) = entry.split_once(':')?;
        keys.split(' ').any(|k| k == key).then_some(lang)
    })
}

fn word_language(w: &str) -> Option<&'static str> {
    let w = w.to_ascii_lowercase();
    if w.starts_with("multi") || w.starts_with("dual") {
        Some("multi")
    } else {
        lookup_lang(WORD_LANGS, &w)
    }
}

fn flag_language(country: &str) -> Option<&'static str> {
    lookup_lang(FLAG_LANGS, country)
}

fn languages(text: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let mut push = |l: &'static str| {
        if !out.contains(&l) {
            out.push(l);
        }
    };
    // Regional indicator symbols: U+1F1E6 (A) … U+1F1FF (Z), in pairs.
    let mut prev: Option<char> = None;
    for c in text.chars() {
        let ri = ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
        match (ri, prev) {
            (true, Some(p)) => {
                let letter = |c: char| char::from(b'A' + (c as u32 - 0x1F1E6) as u8);
                if let Some(l) = flag_language(&format!("{}{}", letter(p), letter(c))) {
                    push(l);
                }
                prev = None;
            }
            (true, None) => prev = Some(c),
            (false, _) => prev = None,
        }
    }
    for m in LANG_WORDS.find_iter(text) {
        if is_multi_subs(m.as_str(), &text[m.end()..]) {
            continue;
        }
        if let Some(l) = word_language(m.as_str()) {
            push(l);
        }
    }
    // A dub that doesn't say which: English, as anime releases mean it
    // ("[English Dub]", "(Dub)", "Dubbed"; "English" is only read in capitals).
    // One that names its language ("Hindi Dub") already has it.
    if out.iter().all(|&l| l == "multi") && DUB_WORDS.is_match(text) {
        out.push("en"); // no other language yet, so no duplicate
    }
    out
}

/// "Multi" that's about the subtitles ("Multi-Subs", "Multi Sub", "MULTi.SUBS"),
/// as anime releases with Japanese audio say: not multi-language audio.
fn is_multi_subs(word: &str, after: &str) -> bool {
    let w = word.to_ascii_lowercase();
    w.starts_with("multi")
        && !w.contains("audio")
        && after.trim_start_matches(['-', '.', '_', ' ']).get(..3).is_some_and(|s| s.eq_ignore_ascii_case("sub"))
}

/// "Dub", "Dubs", "Dubbed": whole words, so Portuguese "Dublado" isn't one.
static DUB_WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bdub(?:s|bed)?\b").unwrap());

/// The order sources come in before the app scores them: CAM rips last, then the
/// tallest picture first, direct links before the rest at the same height. Of a file
/// found twice, the copy kept is the first in this order.
fn listing_order(a: &StreamQuality, b: &StreamQuality) -> std::cmp::Ordering {
    a.low_quality_source
        .cmp(&b.low_quality_source)
        .then(b.resolution.unwrap_or(0).cmp(&a.resolution.unwrap_or(0)))
        .then(b.direct.cmp(&a.direct))
}

pub fn label(q: &StreamQuality) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(r) = q.resolution {
        parts.push(if r == 2160 { "4K".into() } else { format!("{r}p") });
    }
    if q.dolby_vision {
        parts.push("Dolby Vision".into());
    } else if q.hdr10_plus {
        parts.push("HDR10+".into());
    } else if q.hdr {
        parts.push("HDR".into());
    }
    if let Some(c) = q.codec {
        parts.push(c.into());
    }
    if let Some(b) = q.size_bytes {
        parts.push(if b >= 1_000_000_000 {
            format!("{:.1} GB", b as f64 / 1e9)
        } else {
            format!("{} MB", b / 1_000_000)
        });
    }
    if parts.is_empty() {
        "Unknown quality".into()
    } else {
        parts.join(" · ")
    }
}

/// The user's source filters (Settings → Sources). Anything a stream doesn't
/// say about itself (unknown resolution or size) passes: hiding every
/// unlabelled source would hide most direct links.
#[derive(Debug, Clone, Default)]
pub struct StreamFilter {
    /// Hide anything taller than this, e.g. 1080. `None` = any.
    pub max_resolution: Option<u16>,
    /// Hide files larger than this. `None` = any.
    pub max_size_bytes: Option<u64>,
    /// Hide CAM / telesync rips.
    pub hide_cam: bool,
    /// Hide sources whose name or title contains any of these words
    /// (case-insensitive, whole words), e.g. `["HC", "3D"]`.
    pub exclude_words: Vec<String>,
}

struct PreparedExclude {
    phrases: Vec<String>,
    words: Vec<String>,
}

impl PreparedExclude {
    fn new(exclude_words: &[String]) -> Option<Self> {
        let (phrases, words): (Vec<_>, Vec<_>) = exclude_words
            .iter()
            .map(|e| e.trim().to_lowercase())
            .filter(|e| !e.is_empty())
            .partition(|e| e.contains(char::is_whitespace));
        (!phrases.is_empty() || !words.is_empty()).then_some(Self { phrases, words })
    }

    fn matches(&self, stream: &Stream) -> bool {
        let text = [&stream.name, &stream.title, &stream.description]
            .into_iter()
            .flatten()
            .map(|s| s.to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");
        self.phrases.iter().any(|p| text.contains(p.as_str()))
            || (!self.words.is_empty()
                && text
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| !w.is_empty() && self.words.iter().any(|ex| ex == w)))
    }
}

impl StreamFilter {
    pub fn allows(&self, stream: &Stream, q: &StreamQuality) -> bool {
        self.allows_with(stream, q, PreparedExclude::new(&self.exclude_words).as_ref())
    }

    fn allows_with(&self, stream: &Stream, q: &StreamQuality, exclude: Option<&PreparedExclude>) -> bool {
        !self.max_resolution.zip(q.resolution).is_some_and(|(max, r)| r > max)
            && !self.max_size_bytes.zip(q.size_bytes).is_some_and(|(max, s)| s > max)
            && !(self.hide_cam && q.low_quality_source)
            && !exclude.is_some_and(|ex| ex.matches(stream))
    }
}

/// Rank streams from many addons: CAM rips last, tallest picture first. Duplicates (same URL, or the same
/// add-on, name and title) collapse to the first copy in that order. Streams with nothing playable (no URL, torrent or
/// YouTube id) are dropped.
pub fn rank_streams(streams: impl IntoIterator<Item = (String, Stream)>) -> Vec<RankedStream> {
    rank_streams_filtered(streams, &StreamFilter::default()).0
}

/// [`rank_streams`], minus whatever `filter` rules out. Also returns how many
/// were hidden, so the UI can say so instead of looking like fewer results.
pub fn rank_streams_filtered(
    streams: impl IntoIterator<Item = (String, Stream)>,
    filter: &StreamFilter,
) -> (Vec<RankedStream>, usize) {
    rank_asked(streams.into_iter().map(|(addon, stream)| Asked { addon, request: None, stream }), filter, None)
}

/// One add-on's answer to one request.
pub struct Asked {
    pub addon: String,
    /// The id the add-on was asked by.
    pub request: Option<String>,
    pub stream: Stream,
}

/// Parses quality and episode information once for a batch of [`Asked`] streams so incremental
/// add-on partial updates don't re-run regex parsing on already-arrived add-ons.
pub fn prepare_asked(streams: impl IntoIterator<Item = Asked>, wanted: Option<&WantedEpisode>) -> Vec<RankedStream> {
    streams
        .into_iter()
        .filter(|a| a.stream.url.is_some() || a.stream.info_hash.is_some() || a.stream.yt_id.is_some())
        .map(|Asked { addon, request, stream }| {
            let quality = parse_quality(&stream);
            let file = wanted.and_then(|w| file_episode_for(&stream, w));
            RankedStream {
                label: label(&quality),
                quality,
                addon,
                request_id: request,
                file_episode: file.map(|f| f.label(wanted)),
                other_episode: matches!((file, wanted), (Some(f), Some(w)) if !f.fits(w)),
                stream,
            }
        })
        .collect()
}

/// Ranks, deduplicates and filters pre-parsed [`RankedStream`] entries.
pub fn rank_prepared(mut ranked: Vec<RankedStream>, filter: &StreamFilter) -> (Vec<RankedStream>, usize) {
    // Another episode's files last; the copy kept of a file found twice is then the right episode's.
    ranked.sort_by(|a, b| a.other_episode.cmp(&b.other_episode).then(listing_order(&a.quality, &b.quality)));

    let mut seen = std::collections::HashSet::with_capacity(ranked.len());
    ranked.retain(|r| match (&r.stream.url, &r.stream.info_hash) {
        (Some(url), _) => seen.insert(url.clone()),
        // The same file of the same torrent, from any add-on.
        (None, Some(hash)) => seen.insert(format!("{}#{}", hash.to_ascii_lowercase(), r.stream.file_idx.unwrap_or(0))),
        _ => true,
    });
    // The same file from the same add-on under another link (asked by two ids for one episode):
    // its row would read the same twice. Only rows that say what the file is (a title) count.
    let mut rows = std::collections::HashSet::with_capacity(ranked.len());
    ranked.retain(|r| {
        let Some(title) = r.stream.title.as_deref().or(r.stream.description.as_deref()) else { return true };
        rows.insert((r.addon.clone(), r.stream.name.clone(), title.to_owned()))
    });
    // Filter after de-duplicating, so the hidden count is of distinct sources.
    let before = ranked.len();
    let prepared_exclude = PreparedExclude::new(&filter.exclude_words);
    ranked.retain(|r| filter.allows_with(&r.stream, &r.quality, prepared_exclude.as_ref()));
    let hidden = before - ranked.len();
    (ranked, hidden)
}

/// [`rank_streams_filtered`] for the answers to an episode's requests: each
/// source keeps the id it was asked by, and a file that names another episode
/// than `wanted` goes after every other source.
pub fn rank_asked(
    streams: impl IntoIterator<Item = Asked>,
    filter: &StreamFilter,
    wanted: Option<&WantedEpisode>,
) -> (Vec<RankedStream>, usize) {
    rank_prepared(prepare_asked(streams, wanted), filter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(name: &str, title: &str) -> Stream {
        Stream {
            name: Some(name.into()),
            title: Some(title.into()),
            url: Some(format!("https://example.com/{title}")),
            ..Default::default()
        }
    }
    fn hinted(title: &str, hints: serde_json::Value) -> Stream {
        Stream { behavior_hints: Some(hints), ..stream("Addon", title) }
    }

    #[test]
    fn ordering_dedup_torrents_and_episode_placement() {
        let q = |resolution, direct, low_quality_source| StreamQuality {
            resolution,
            direct,
            low_quality_source,
            ..Default::default()
        };
        let mut list =
            [q(Some(1080), false, false), q(Some(2160), true, true), q(None, true, false), q(Some(1080), true, false)];
        list.sort_by(listing_order);
        assert_eq!(
            list,
            [q(Some(1080), true, false), q(Some(1080), false, false), q(None, true, false), q(Some(2160), true, true)]
        );

        let cams = rank_streams([
            ("a".into(), stream("Addon 1080p", "Movie.2024.HDCAM.x264")),
            ("a".into(), stream("Addon 720p", "Movie.2024.720p.WEB")),
        ]);
        assert!(cams[0].label.starts_with("720p"));

        let asked = |request: &str, title: &str| Asked {
            addon: "a".into(),
            request: Some(request.into()),
            stream: stream("Addon\n1080p", title),
        };
        let want = WantedEpisode::from_ids(["tt0000001:1:5", "kitsu:12:5"], &[]).unwrap();
        let (ranked, _) = rank_asked(
            [
                asked("kitsu:12:5", "[Group] Made Up Show - 06 (2160p)"),
                asked("tt0000001:1:5", "Made.Up.Show.S01E05.720p.WEB"),
                asked("tt0000001:1:5", "Made.Up.Show.S01.1080p.WEB"),
                asked("kitsu:12:5", "[Group] Made Up Show - 05 (480p)"),
            ],
            &StreamFilter::default(),
            Some(&want),
        );
        let rows: Vec<_> = ranked
            .iter()
            .map(|r| (r.request_id.as_deref().unwrap(), r.file_episode.as_deref(), r.other_episode))
            .collect();
        assert_eq!(
            rows,
            [
                ("tt0000001:1:5", Some("Season 1, Episode 5"), false),
                ("tt0000001:1:5", None, false),
                ("kitsu:12:5", Some("Episode 5"), false),
                ("kitsu:12:5", Some("Episode 6"), true),
            ]
        );
        let (film, _) = rank_asked([asked("tt0000002", "Made Up Film - 06 (2160p)")], &StreamFilter::default(), None);
        assert!(!film[0].other_episode && film[0].file_episode.is_none());

        // Same file under two links collapses per add-on, keeps second add-on and other size.
        let a = stream("Addon\n1080p", "Show.S01E01.1080p.WEB\n💾 1.0 GB");
        let b = Stream { url: Some("https://example.com/other-link".into()), ..a.clone() };
        let other = Stream {
            url: Some("https://example.com/third".into()),
            title: Some("Show.S01E01.1080p.WEB\n💾 1.1 GB".into()),
            ..a.clone()
        };
        let from_b = Stream { url: Some("https://example.org/b".into()), ..a.clone() };
        let urls: Vec<_> = rank_streams([("a".into(), a), ("a".into(), b), ("a".into(), other), ("b".into(), from_b)])
            .into_iter()
            .filter_map(|r| r.stream.url)
            .collect();
        assert_eq!(urls.len(), 3, "{urls:?}");
        assert!(
            urls.iter().any(|u| u == "https://example.org/b") && urls.iter().any(|u| u == "https://example.com/third")
        );

        // Torrents dedupe case-insensitively per file_idx and rank below direct links.
        let torrent = |idx: Option<u32>, title: &str, hash: &str| Stream {
            name: Some("Addon\n1080p".into()),
            title: Some(title.into()),
            info_hash: Some(hash.into()),
            file_idx: idx,
            ..Default::default()
        };
        let ranked = rank_streams([
            ("a".into(), torrent(Some(1), "Show.S01E01.1080p.WEB", "0123456789ABCDEF0123456789abcdef01234567")),
            ("b".into(), torrent(Some(1), "Other", "0123456789abcdef0123456789abcdef01234567")),
            ("a".into(), torrent(Some(2), "Show.S01E02.1080p.WEB", "0123456789ABCDEF0123456789abcdef01234567")),
            ("a".into(), stream("Addon\n1080p", "Show.S01E01.1080p.WEB.direct")),
        ]);
        assert_eq!(ranked.len(), 3);
        assert!(ranked[0].quality.direct && ranked[0].stream.url.is_some());
        assert!(ranked[1..].iter().all(|r| !r.quality.direct && r.stream.info_hash.is_some()));
    }

    #[test]
    fn parses_quality_hints_sources_hdr_and_codecs() {
        for (title, expected) in [
            ("[Studio] Show - 47 (1080p) [A1B2C3D4].mkv\n💾 1.4 GB", Some("Studio")),
            ("Movie.2024.1080p.WEB-DL.DDP5.1.H.264-ACME\n💾 6 GB", Some("ACME")),
            ("Movie.2024.2160p.BluRay.x265-ACME[tag]", Some("ACME")),
            ("Show.S01E01.1080p.WEB-DL", None),
            ("Show S01E01 1080p WEB-DL\n💾 1 GB", None),
        ] {
            assert_eq!(parse_quality(&stream("Addon\n1080p", title)).source.as_deref(), expected, "{title}");
        }
        let q = parse_quality(&hinted(
            "Film (2010)",
            serde_json::json!({ "filename": "Film.2010.1080p.BluRay.x265-ACME.mkv", "videoSize": 4_512_345_678u64 }),
        ));
        assert_eq!(
            (q.resolution, q.codec, q.size_bytes, q.source.as_deref()),
            (Some(1080), Some("HEVC"), Some(4_512_345_678), Some("ACME"))
        );
        assert_eq!(label(&q), "1080p · HEVC · 4.5 GB");

        for (hints, expected) in [
            (serde_json::json!({ "videoSize": 4_412_345_678u64 }), Some(4_412_345_678)),
            (serde_json::json!({ "videoSize": 0 }), Some(4_400_000_000)),
            (serde_json::json!({ "videoSize": "big" }), Some(4_400_000_000)),
            (serde_json::json!({ "videoSize": -1 }), Some(4_400_000_000)),
            (serde_json::json!({ "filename": "  " }), Some(4_400_000_000)),
        ] {
            assert_eq!(parse_quality(&hinted("Film.2010.720p.WEB\n💾 4.4 GB", hints)).size_bytes, expected);
        }

        let q = parse_quality(&stream("Addon\n4k HDR", "Show.S01E01.2160p.WEB-DL.DV.HDR.H265\n💾 12.4 GB"));
        assert_eq!(
            (q.resolution, q.hdr, q.dolby_vision, q.direct, q.codec, q.size_bytes),
            (Some(2160), true, true, true, Some("HEVC"), Some(12_400_000_000))
        );
        assert_eq!(label(&q), "4K · Dolby Vision · HEVC · 12.4 GB");

        let q = parse_quality(&stream("Addon\n4k", "Film.2026.2160p.WEB-DL.HDR10+.AV2-GROUP\n💾 9.5 GB"));
        assert!(q.hdr && q.hdr10_plus && !q.dolby_vision && q.codec == Some("AV2"));
        assert_eq!(label(&q), "4K · HDR10+ · AV2 · 9.5 GB");
        let plus = parse_quality(&stream("Addon", "Film.2026.2160p.HDR10Plus.AV1-GROUP"));
        assert!(plus.hdr && plus.hdr10_plus && plus.codec == Some("AV1"));
    }

    #[test]
    fn finds_languages_tags_multi_subs_and_dubs() {
        let langs = |title: &str| parse_quality(&stream("Addon\n1080p", title)).languages;
        let q = parse_quality(&stream(
            "Addon 4k",
            "Movie.2024.2160p.BluRay.REMUX.HDR10+.TrueHD.Atmos.7.1.MULTi\n💾 60 GB 🇮🇹 / 🇬🇧",
        ));
        assert_eq!(q.languages, ["it", "en", "multi"]);
        for tag in ["Remux", "Atmos", "HDR10+", "7.1", "BluRay"] {
            assert!(q.tags.contains(&tag), "{tag}");
        }
        let job = parse_quality(&stream("Addon 1080p", "The.Italian.Job.2003.1080p.WEB-DL.x264"));
        assert!(job.languages.is_empty() && job.tags == ["WEB-DL"]);
        assert_eq!(langs("Film.2019.ITALIAN.1080p.WEBRip"), ["it"]);

        for title in [
            "[Studio] Kurogane Rite S01 [1080p][HEVC x265 10bit][Multi-Subs]\n💾 9 GB",
            "[Studio] Elsewind - 12 [1080p HEVC x265 10Bit][AAC] (Multi Subs)\n💾 400 MB",
            "Paleblade.HNAW.S02E01.1080p.WEB.H264.MULTi.SUBS-GROUP\n💾 1.4 GB",
            "[Studio] Tontonmaru - 01 [1080p][Multiple Subtitle][ENG][POR-BR]\n💾 1.4 GB",
        ] {
            assert!(!langs(title).contains(&"multi"), "{title}");
        }
        for (title, expected) in [
            ("[Studio] Ember Hunter [Dual Audio][1080p][HEVC 10bit x265][AAC][Multi Sub]", &["multi"][..]),
            ("Movie.2024.1080p.BluRay.MULTi.AUDIO.x264", &["multi"]),
            ("Movie.2024.2160p.REMUX.MULTi\n🇮🇹 / 🇬🇧", &["it", "en", "multi"]),
            ("[Studio] Elsewind - 01 (NF WEB 1080p AVC AAC) [English Dub]", &["en"]),
            ("Paleblade Hundred-Night Ash War S01E01 1080p WEB H264 (Dub)\n💾 1.2 GB", &["en"]),
            ("One.Piece.1089.1080p.WEB.x264-Dubbed\n💾 1.4 GB", &["en"]),
            ("[Dual Audio] Kurogane Rite S01 Dubs 1080p", &["multi", "en"]),
            ("Kazeori Arashi-hen 001 [Hindi Dub] 720p", &["hi"]),
            ("Tower of Glass S01E01 1080p Dub\n🇪🇸", &["es"]),
            ("Kurogane Rite 01 1080p Dublado", &["pt"]),
            ("Dubai Bling S01E01 1080p WEB", &[]),
            ("[Studio] Kurogane Rite - 47 (1080p) [A1B2C3D4].mkv\n💾 1.4 GB", &[]),
        ] {
            assert_eq!(langs(title), expected, "{title}");
        }
    }

    #[test]
    fn filters_hide_and_count() {
        let all = || {
            vec![
                ("a".to_string(), stream("T 4k", "Movie.2160p.HC.x265 💾 30 GB")),
                ("a".to_string(), stream("T 1080p", "Movie.1080p.WEB 💾 4 GB")),
                ("a".to_string(), stream("T 720p", "Movie.HDCAM.720p")),
                ("a".to_string(), stream("Direct", "Movie")),
            ]
        };
        for (filter, expected) in [
            (StreamFilter { max_resolution: Some(1080), ..Default::default() }, (3, 1)),
            (StreamFilter { max_size_bytes: Some(10_000_000_000), ..Default::default() }, (3, 1)),
            (StreamFilter { exclude_words: vec!["hc".into()], ..Default::default() }, (3, 1)),
            (StreamFilter { exclude_words: vec!["ire".into()], ..Default::default() }, (4, 0)),
        ] {
            let (kept, hidden) = rank_streams_filtered(all(), &filter);
            assert_eq!((kept.len(), hidden), expected);
        }
        let (kept, _) = rank_streams_filtered(all(), &StreamFilter { hide_cam: true, ..Default::default() });
        assert!(kept.iter().all(|r| !r.quality.low_quality_source));
    }
}
