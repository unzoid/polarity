//! Everything known about one source, for somebody who wonders where it comes from and why it stands where it does.
//! Nothing here shows a key: what looks like one is left out, also of what is copied.

use crate::languages;
use crate::say;
use crate::sources::Source;
use crate::words::{self, t};
use regex::Regex;
use reqwest::Url;
use serde_json::Value;
use std::sync::LazyLock;

/// Stands where a key was.
const MASK: &str = "•••";

#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub title: &'static str,
    pub facts: Vec<Fact>,
}

/// Where a source stands among all that were found, from 1.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub at: usize,
    pub of: usize,
}

struct Facts(Vec<Fact>);

impl Facts {
    fn add(&mut self, name: impl Into<String>, value: Option<impl Into<String>>) {
        let value = value.map(Into::into).unwrap_or_default();
        if !value.trim().is_empty() {
            self.0.push(Fact { name: name.into(), value });
        }
    }
}

impl Source {
    /// Such as `1080p · HEVC`.
    pub fn in_short(&self) -> String {
        let lines = self.lines.map(lines);
        let facts: Vec<_> =
            lines.into_iter().chain(self.features.iter().map(|feature| (*feature).to_owned())).collect();
        words::joined(&facts[..facts.len().min(3)], " · ")
    }

    pub fn provenance(&self, place: Option<Place>, is_last_used: bool) -> Vec<Part> {
        let parts = [
            Part { title: t("From the add-on"), facts: self.told() },
            Part { title: t("Where it came from"), facts: self.origin() },
            Part { title: t("What Polarity read"), facts: self.reading(is_last_used) },
            Part { title: t("Why it ranks here"), facts: self.standing(place) },
        ];
        parts.into_iter().filter(|part| !part.facts.is_empty()).collect()
    }

    /// What the add-on wrote, word by word.
    fn told(&self) -> Vec<Fact> {
        let stream = &self.stream;
        let mut facts = Facts(Vec::new());
        facts.add(t("Name"), stream.name.as_deref().map(mask_text));
        facts.add(t("Title"), stream.title.as_deref().map(mask_text));
        facts.add(t("Description"), stream.description.as_deref().map(mask_text));
        facts.add("URL", stream.url.as_deref().map(mask_url));
        // It is what a torrent is called, and no key.
        facts.add("Info hash", stream.info_hash.clone());
        facts.add("fileIdx", stream.file_idx.map(|index| index.to_string()));
        let hints = stream.behavior_hints.as_ref().and_then(Value::as_object);
        for (name, value) in hints.into_iter().flatten() {
            let name = mask_text(name);
            let value = match value {
                Value::Null => continue,
                // Which headers there are says enough. They can hold a sign-in.
                Value::Object(inner) if name == "proxyHeaders" => {
                    let sides = inner.values().filter_map(Value::as_object);
                    sides
                        .flat_map(|side| side.keys())
                        .map(|name| format!("{}: {MASK}", mask_text(name)))
                        .collect::<Vec<_>>()
                        .join("\n")
                }
                Value::Object(inner) => {
                    format!("{{ {} }}", mask_text(&inner.keys().cloned().collect::<Vec<_>>().join(", ")))
                }
                Value::Number(bytes) if name == "videoSize" => {
                    let told = bytes.as_u64().map(crate::sources::told_size);
                    told.map_or_else(|| bytes.to_string(), |told| format!("{told} ({bytes} B)"))
                }
                Value::String(text) => mask_text(text),
                other => mask_text(&other.to_string()),
            };
            facts.add(name, Some(value));
        }
        facts.0
    }

    fn origin(&self) -> Vec<Fact> {
        let mut facts = Facts(Vec::new());
        facts.add(t("Add-on"), Some(self.addon.clone()));
        facts.add(t("Request"), self.asked_by.as_deref().map(request));
        facts.0
    }

    fn reading(&self, is_last_used: bool) -> Vec<Fact> {
        let yes = |is_so: bool| is_so.then(|| t("Yes"));
        let named = |codes: &[&'static str]| {
            let names: Vec<_> = codes.iter().map(|code| crate::choice::language(code)).collect();
            Some(words::joined(&names, words::comma()))
        };
        let mut facts = Facts(Vec::new());
        facts.add(t("Resolution"), Some(self.lines.map_or_else(|| t("Not stated").to_owned(), lines)));
        facts.add(t("Features"), Some(words::joined(&self.features, words::comma())));
        facts.add(t("Size"), self.size());
        facts.add(t("Seeders"), self.seeders.map(|count| count.to_string()));
        facts.add(
            t("Audio"),
            if self.languages.is_empty() { Some(t("Not stated").to_owned()) } else { named(&self.languages) },
        );
        facts.add(t("Subtitles"), named(&self.subtitles));
        facts.add(t("Release group"), self.group.clone());
        facts.add(t("Names the episode"), self.says.clone());
        facts.add(t("May be another episode"), yes(self.is_other_episode));
        facts.add(t("May be another title"), yes(self.is_other_title));
        facts.add(t("Filmed in a cinema"), yes(self.is_filmed));
        facts.add(t("Larger than your free disk space"), yes(self.is_too_large));
        facts.add(t("Last used"), yes(is_last_used));
        facts.0
    }

    fn standing(&self, place: Option<Place>) -> Vec<Fact> {
        let mut facts = Facts(Vec::new());
        facts.add(t("Rank"), place.map(|Place { at, of }| say!("{} of {}", at, of)));
        if self.points.is_empty() {
            return facts.0;
        }
        facts.add(t("Points"), Some(number(self.points.iter().map(|(_, points)| points).sum(), false)));
        let mut points = self.points.clone();
        points.sort_by(|(_, one), (_, other)| other.abs().total_cmp(&one.abs()));
        for (reason, points) in points {
            facts.add(why(&reason), Some(number(points, true)));
        }
        facts.0
    }
}

/// All of it as text, to be sent to somebody.
pub fn as_text(parts: &[Part]) -> String {
    let part = |part: &Part| {
        let facts = part.facts.iter().map(|fact| format!("  {}: {}", fact.name, fact.value.replace('\n', "\n    ")));
        std::iter::once(part.title.to_owned()).chain(facts).collect::<Vec<_>>().join("\n")
    };
    parts.iter().map(part).collect::<Vec<_>>().join("\n\n")
}

fn lines(lines: u16) -> String {
    if lines >= 2160 { format!("4K ({lines}p)") } else { format!("{lines}p") }
}

fn number(value: f64, has_sign: bool) -> String {
    let value = (value * 10.0).round() / 10.0;
    let sign = match value {
        ..0.0 => "−",
        _ if has_sign => "+",
        _ => "",
    };
    format!("{sign}{}", value.abs())
}

/// Which catalog knows the title by that id, and the episode of it.
fn request(id: &str) -> String {
    let parts: Vec<_> = id.split(':').collect();
    match parts[..] {
        ["kitsu", show] => format!("Kitsu {show}"),
        ["kitsu", show, episode] => format!("Kitsu {show} · E{episode}"),
        [show] if show.starts_with("tt") => format!("IMDb {show}"),
        [show, season, episode] if show.starts_with("tt") => format!("IMDb {show} · S{season} E{episode}"),
        _ => mask_text(id),
    }
}

/// What speaks for a source or against it, in the language of the user as far as it is one of the usual ones.
fn why(reason: &str) -> String {
    let language = |start| reason.strip_prefix(start).map(languages::name_of);
    if let Some(name) = language("Audio in ") {
        return say!("{name} audio"; name = name);
    }
    if let Some(name) = language("Audio not in ") {
        return say!("No {name} audio"; name = name);
    }
    if let Some(name) = language("Subtitles in ") {
        return say!("{name} subtitles"; name = name);
    }
    match reason {
        "Direct link" => t("Direct stream"),
        "Multi-audio" => t("Multi-audio"),
        "File names this episode" => t("Names the episode"),
        "Bitrate above similar sources" => t("High bitrate"),
        "Bitrate well below similar sources" => t("Low bitrate"),
        "Bigger than this screen shows" => t("More than this display shows"),
        "CAM or telesync" => t("Filmed in a cinema"),
        "Unknown resolution" => t("Resolution not stated"),
        other => return mask_text(other),
    }
    .to_owned()
}

static UUID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b").expect("a pattern")
});
static RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9+/=~%]{16,}").expect("a pattern"));
static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\b[a-z][a-z0-9+.-]*://[^\s"'<>()]+"#).expect("a pattern"));
static HOME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?:/home/|/Users/|[A-Za-z]:\\Users\\)[^\s/\\"']+"#).expect("a pattern"));
const NAMES: &str = "api[-_]?key|apikey|key|token|access[-_]?token|auth|authorization|secret|password|passwd|pass|pwd|session|sid|sig|signature|credentials?|bearer|cookie";
static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("(?i)^(?:{NAMES})$")).expect("a pattern"));
static PAIR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r#"(?i)\b({NAMES})(\s*[=:]\s*)("[^"]*"|'[^']*'|[^\s&,;"']+)"#)).expect("a pattern")
});

/// Long runs without a word in them. Names of files have points and spaces.
fn is_key(run: &str) -> bool {
    let has = |is_it: fn(&char) -> bool| run.chars().any(|sign| is_it(&sign));
    run.len() >= 24 || has(char::is_ascii_digit) && has(char::is_ascii_alphabetic)
}

fn has_key(text: &str) -> bool {
    text.contains(['{', '}']) || UUID.is_match(text) || RUN.find_iter(text).any(|run| is_key(run.as_str()))
}

fn host(link: &Url) -> String {
    let Some(host) = link.host_str() else { return String::new() };
    let is_own = |host: &str| [".local", ".lan", ".home", ".internal"].iter().any(|end| host.ends_with(end));
    let address = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>();
    let (is_here, is_near) = match address {
        Ok(std::net::IpAddr::V4(at)) => (at.is_loopback(), at.is_private() || at.is_link_local()),
        Ok(std::net::IpAddr::V6(at)) => (at.is_loopback(), at.is_unique_local() || at.is_unicast_link_local()),
        Err(_) => (host == "localhost", is_own(&host.to_ascii_lowercase())),
    };
    match link.port() {
        _ if is_here => "this-computer".to_owned(),
        _ if is_near => "a-device-on-your-network".to_owned(),
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

/// The link with its host and the shape of its path, and none of the values in it.
fn mask_url(link: &str) -> String {
    let Ok(link) = Url::parse(link) else { return MASK.to_owned() };
    if !link.has_host() {
        return format!("{}:{MASK}", link.scheme());
    }
    let mut path = String::new();
    let mut before = String::new();
    for part in link.path_segments().into_iter().flatten() {
        let part = crate::addons::decoded(part);
        let is_secret = has_key(&part) || NAME.is_match(&before);
        path += "/";
        path += if is_secret && !part.is_empty() { MASK } else { &part };
        before = part;
    }
    let mut names: Vec<String> = Vec::new();
    for (name, _) in link.query_pairs() {
        let name = format!("{}={MASK}", if has_key(&name) { MASK } else { &*name });
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let user = if link.username().is_empty() && link.password().is_none() { String::new() } else { format!("{MASK}@") };
    let query = if names.is_empty() { String::new() } else { format!("?{}", names.join("&")) };
    let end = if link.fragment().is_some() { format!("#{MASK}") } else { String::new() };
    format!("{}://{user}{}{path}{query}{end}", link.scheme(), host(&link))
}

/// The same for text that can have links and keys in it.
fn mask_text(text: &str) -> String {
    let text = LINK.replace_all(text, |found: &regex::Captures| mask_url(&found[0]));
    let text = PAIR.replace_all(&text, |found: &regex::Captures| format!("{}{}{MASK}", &found[1], &found[2]));
    let text = HOME.replace_all(&text, "~");
    let text = UUID.replace_all(&text, MASK);
    let run = |found: &regex::Captures| if is_key(&found[0]) { MASK.to_owned() } else { found[0].to_owned() };
    RUN.replace_all(&text, run).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use polar_addon::Stream;

    const HEX: &str = "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6";

    #[test]
    fn links_keep_their_shape_and_lose_their_keys() {
        for (link, masked) in [
            ("https://user:Pw0rdXyz77@media.example.com/film.mkv", "https://•••@media.example.com/film.mkv"),
            (
                "https://media.example.com/film.mkv?apikey=Q1w2e3r4&t=k3y",
                "https://media.example.com/film.mkv?apikey=•••&t=•••",
            ),
            (&format!("https://media.example.com/{HEX}/film.mkv"), "https://media.example.com/•••/film.mkv"),
            ("https://media.example.com/token/abc123/film.mkv", "https://media.example.com/token/•••/film.mkv"),
            (
                "https://addon.example.org/%7B%22apiKey%22%3A%22K9%22%7D/manifest.json",
                "https://addon.example.org/•••/manifest.json",
            ),
            (
                "https://media.example.com/files/123e4567-e89b-12d3-a456-426614174000/film.mkv",
                "https://media.example.com/files/•••/film.mkv",
            ),
            ("https://media.example.com/film.mkv#access_token=Fr4gm3nt", "https://media.example.com/film.mkv#•••"),
            (
                "https://media.example.com/eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dBjftJeZ4CVPmB92K27uhbUJU1p1r/a.mkv",
                "https://media.example.com/•••/a.mkv",
            ),
            (
                "https://media.example.com/Some.Film.2024.2160p.WEB-DL.x265-GROUP.mkv",
                "https://media.example.com/Some.Film.2024.2160p.WEB-DL.x265-GROUP.mkv",
            ),
            ("http://192.168.1.20:8096/Videos/1/stream", "http://a-device-on-your-network/Videos/1/stream"),
            ("http://127.0.0.1:11470/film.mkv", "http://this-computer/film.mkv"),
            ("not a link", MASK),
        ] {
            assert_eq!(mask_url(link), masked);
        }
        let name = "Some.Film.2024.1080p.WEB-DL.DDP5.1.H.264-GROUP";
        assert_eq!(mask_text(name), name);
        let text = mask_text(&format!(
            "see https://media.example.com/a.mkv?t={HEX} with apikey=TxtK3y, token: \"TxtK3y\" in /home/someone/x"
        ));
        assert_eq!(text, "see https://media.example.com/a.mkv?t=••• with apikey=•••, token: ••• in ~/x");
    }

    #[test]
    fn everything_about_a_source_is_told_without_its_keys() {
        let stream = Stream {
            url: Some(format!("https://addon.example.org/{HEX}/play")),
            name: Some("Open Films\n4K".into()),
            title: Some("Some.Film.2024.2160p.WEB-DL.x265-GROUP".into()),
            behavior_hints: Some(serde_json::json!({
                "videoSize": 14_200_000_000_u64,
                "proxyHeaders": { "request": { "Authorization": "Bearer HdrT0kenValue1234567" } },
                "nested": { "token": "H1ntSecretValue2468" },
            })),
            ..Stream::default()
        };
        let source = Source {
            stream,
            addon: "Open Films".into(),
            lines: Some(2160),
            features: vec!["HDR", "HEVC"],
            languages: vec!["en", "ja"],
            asked_by: Some("tt0000000:1:5".into()),
            points: vec![
                ("Direct link".into(), 10.0),
                ("4K".into(), 40.0),
                ("Bitrate well below similar sources".into(), -4.0),
            ],
            ..Source::default()
        };
        assert_eq!(source.in_short(), "4K (2160p) · HDR · HEVC");
        let text = as_text(&source.provenance(Some(Place { at: 2, of: 9 }), true));
        for told in [
            "URL: https://addon.example.org/•••/play",
            "Name: Open Films\n    4K",
            "Authorization: •••",
            "nested: { token }",
            "videoSize: 14.2 GB (14200000000 B)",
            "IMDb tt0000000 · S1 E5",
            "Audio: English, Japanese",
            "Last used: Yes",
            "Rank: 2 of 9\n  Points: 46\n  4K: +40\n  Direct stream: +10\n  Low bitrate: −4",
        ] {
            assert!(text.contains(told), "{told} is not in\n{text}");
        }
        assert!(!text.contains(HEX) && !text.contains("HdrT0ken") && !text.contains("H1ntSecret"));
        assert_eq!(request("kitsu:12:5"), "Kitsu 12 · E5");
    }
}
