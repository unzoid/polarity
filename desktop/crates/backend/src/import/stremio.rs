//! The file somebody gets when they export their data from Stremio.

use crate::title::{Kind, Meta, Video};
use base64::Engine as _;
use chrono::DateTime;
use flate2::read::ZlibDecoder;
use polar_addon::types::Manifest;
use polar_library::LibraryItem;
use polar_library::export::ExportProgress;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read as _;

/// Where the library can be in the file.
const PLACES: [&str; 4] = ["library", "library_recent", "libraryRecent", "items"];
const MOST_BITS: u64 = 64 * 1024;

#[derive(Debug, Default)]
pub struct Kept {
    pub items: Vec<Item>,
    /// The link and what is behind it.
    pub addons: Vec<(String, Manifest)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// What was removed there can still have been watched.
    pub is_kept: bool,
    added: u64,
    last: u64,
    /// The video, where it was left and how long it is, in seconds.
    left: Option<(String, f64, f64)>,
    is_seen: bool,
    /// Which episodes were seen, as Stremio packs them.
    seen: Option<String>,
}

fn time(value: &Value) -> u64 {
    let text =
        value.as_str().and_then(|text| DateTime::parse_from_rfc3339(text).ok()).map(|time| time.timestamp_millis());
    text.or_else(|| value.as_i64()).and_then(|time| u64::try_from(time).ok()).unwrap_or(0)
}

fn words(value: &Value) -> Option<String> {
    value.as_str().filter(|words| !words.is_empty()).map(str::to_owned)
}

fn read_item(raw: &Value) -> Option<Item> {
    let item = if raw["d"].is_object() { &raw["d"] } else { raw };
    let given = words(&item["_id"]).or_else(|| words(&raw["__id"]))?;
    let id = given.to_lowercase();
    let digits = id.strip_prefix("tt").or_else(|| id.strip_prefix("kitsu:"))?;
    if digits.is_empty() || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    let state = &item["state"];
    let kind = match item["type"].as_str()? {
        "movie" => Kind::Movie,
        "series" => Kind::Series,
        _ => return None,
    };
    let changed = [&item["_mtime"], &raw["_mtime"]].into_iter().map(time).find(|time| *time > 0).unwrap_or(0);
    let or_changed = |time: u64| if time > 0 { time } else { changed };
    let is_removed = item["removed"] == true;
    let number = |value: &Value| value.as_f64().unwrap_or(0.0) / 1000.0;
    let (at, length) = (number(&state["timeOffset"]), number(&state["duration"]));
    let video = words(&state["video_id"])
        .map(|video| video.replacen(&given, &id, 1))
        .or_else(|| (kind == Kind::Movie).then(|| id.clone()));
    let counts = |value: &Value| value.as_f64().is_some_and(|times| times > 0.0);
    Some(Item {
        name: words(&item["name"]).unwrap_or_else(|| id.clone()),
        kind,
        is_kept: !is_removed,
        added: or_changed(time(&item["_ctime"])),
        last: or_changed(time(&state["lastWatched"])),
        left: video
            .filter(|_| (!is_removed || item["temp"] == true) && at > 0.0 && length > 0.0)
            .map(|video| (video, at, length)),
        is_seen: kind == Kind::Movie && (counts(&state["timesWatched"]) || counts(&state["flaggedWatched"])),
        seen: words(&state["watched"]).filter(|_| kind == Kind::Series).map(|seen| seen.replacen(&given, &id, 1)),
        id,
    })
}

fn is_item(value: &Value) -> bool {
    value["d"].is_object() || (value["_id"].is_string() && (value["type"].is_string() || value["state"].is_object()))
}

/// Items can be a list, or lie by their ids a few levels down.
fn collect(value: &Value, depth: u8, all: &mut Vec<Item>) {
    let parts: Box<dyn Iterator<Item = &Value>> = match value {
        Value::Array(parts) => Box::new(parts.iter()),
        Value::Object(parts) => Box::new(parts.values()),
        _ => return,
    };
    for part in parts {
        if is_item(part) {
            all.extend(read_item(part));
        } else if depth > 0 {
            collect(part, depth - 1, all);
        }
    }
}

/// `None` if it is not a file of Stremio.
pub fn read(file: &Value) -> Option<Kept> {
    let addons = if file["addons"].is_object() { &file["addons"]["addons"] } else { &file["addons"] };
    let places: Vec<_> = if file.is_array() {
        vec![file]
    } else {
        PLACES.iter().map(|place| &file[*place]).filter(|place| !place.is_null()).collect()
    };
    if places.is_empty() && !addons.is_array() {
        return None;
    }
    let mut all = Vec::new();
    places.into_iter().for_each(|place| collect(place, 3, &mut all));
    if file.is_array() && all.is_empty() {
        return None;
    }
    // The same title can be in it twice. The last time counts.
    all.sort_by_key(|item| item.last);
    let mut items: Vec<Item> = Vec::new();
    let mut at = HashMap::new();
    for item in all {
        match at.get(&item.id) {
            Some(place) => items[*place] = item,
            None => {
                at.insert(item.id.clone(), items.len());
                items.push(item);
            }
        }
    }
    let addons = addons
        .as_array()
        .into_iter()
        .flatten()
        .filter(|addon| addon["flags"]["protected"] != true)
        .filter_map(|addon| {
            let link = addon["transportUrl"]
                .as_str()
                .filter(|link| link.starts_with("https://") || link.starts_with("http://"))?;
            Some((polar_addon::normalize_manifest_url(link), serde_json::from_value(addon["manifest"].clone()).ok()?))
        });
    Some(Kept { items, addons: addons.collect() })
}

impl Item {
    /// Whether the episodes have to be known to say which ones were seen.
    pub fn needs_episodes(&self) -> bool {
        self.kind == Kind::Series && (self.seen.is_some() || self.left.is_some())
    }

    pub fn on_list(&self) -> LibraryItem {
        LibraryItem {
            id: self.id.clone(),
            ty: self.kind.name().into(),
            name: self.name.clone(),
            poster: None,
            added_at: self.added,
            updated_at: 0,
        }
    }

    /// What was watched of it. `None` if it cannot be told which episodes were.
    pub fn watched_with(&self, meta: Option<&Meta>) -> Option<Vec<ExportProgress>> {
        let mut all: HashMap<&str, ExportProgress> = HashMap::new();
        let videos = meta.map(|meta| meta.videos.as_slice()).unwrap_or_default();
        let seen = self.seen.as_deref().map(|seen| seen_of(seen, videos)).unwrap_or_default();
        let is_lost = self.seen.is_some() && seen.is_none();
        let seen = seen.unwrap_or_default();
        for (place, video) in seen.iter().enumerate() {
            // They stay in order.
            let at = self.last.saturating_sub((seen.len() - place) as u64);
            all.insert(&video.id, self.progress(&video.id, Some(video), 1.0, 1.0, at));
        }
        if self.is_seen {
            all.insert(&self.id, self.progress(&self.id, None, 1.0, 1.0, self.last));
        }
        if let Some((video, at, length)) = &self.left {
            let episode = videos.iter().find(|other| other.id == *video);
            if self.kind == Kind::Movie || episode.is_some() {
                all.insert(video, self.progress(video, episode, *at, *length, self.last));
            }
        }
        (!is_lost || !all.is_empty()).then(|| all.into_values().collect())
    }

    fn progress(&self, video: &str, episode: Option<&Video>, position: f64, duration: f64, at: u64) -> ExportProgress {
        ExportProgress {
            meta_id: self.id.clone(),
            video_id: video.to_owned(),
            ty: self.kind.name().into(),
            name: self.name.clone(),
            poster: None,
            background: None,
            season: episode.map(|episode| episode.season),
            episode: episode.map(|episode| episode.episode),
            episode_title: episode.map(|episode| episode.title.clone()).filter(|title| !title.is_empty()),
            position,
            duration,
            updated_at: at,
        }
    }
}

/// `tt1:2:5:14:<bits>`: one bit for each episode in order, how many there were, and the last one that was seen.
/// By that one the bits still fit when episodes were added before it.
fn seen_of<'a>(packed: &str, videos: &'a [Video]) -> Option<Vec<&'a Video>> {
    let (rest, bits) = packed.rsplit_once(':')?;
    let (anchor, length) = rest.rsplit_once(':')?;
    let length: i64 = length.parse().ok()?;
    let bits = base64::engine::general_purpose::STANDARD.decode(bits).ok()?;
    let mut bytes = Vec::new();
    ZlibDecoder::new(bits.as_slice()).take(MOST_BITS).read_to_end(&mut bytes).ok()?;
    let mut order: Vec<_> = videos.iter().collect();
    order.sort_by(|one, two| (one.season, one.episode, &one.released).cmp(&(two.season, two.episode, &two.released)));
    let place = i64::try_from(order.iter().position(|video| video.id == anchor)?).ok()?;
    let is_set =
        |at: i64| usize::try_from(at).is_ok_and(|at| bytes.get(at / 8).is_some_and(|byte| byte >> (at % 8) & 1 == 1));
    Some(
        order
            .into_iter()
            .enumerate()
            .filter(|(at, _)| is_set(*at as i64 + length - place - 1))
            .map(|(_, video)| video)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write as _;

    fn packed(anchor: &str, length: usize, bits: &[u8]) -> String {
        let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        zlib.write_all(bits).unwrap();
        format!("{anchor}:{length}:{}", base64::engine::general_purpose::STANDARD.encode(zlib.finish().unwrap()))
    }

    fn episodes(count: u32) -> Vec<Video> {
        (1..=count)
            .map(|episode| Video { id: format!("tt2:1:{episode}"), season: 1, episode, ..Video::default() })
            .collect()
    }

    #[test]
    fn the_library_and_the_add_ons_are_read() {
        let kept = read(&json!({
            "library": { "a": [
                { "_id": "tt1", "type": "movie", "name": "One", "_ctime": "2024-01-01T00:00:00Z", "state": { "timesWatched": 1, "lastWatched": "2024-02-01T00:00:00.000Z" } },
                { "_id": "tt2", "type": "series", "name": "Two", "removed": true, "temp": true, "state": { "video_id": "tt2:1:2", "timeOffset": 60000, "duration": 600000 } },
                { "_id": "yt:x", "type": "channel", "name": "Not this" },
            ]},
            "addons": [
                { "transportUrl": "https://example.org/manifest.json", "manifest": { "id": "org.example", "version": "1.0.0", "name": "Example" } },
                { "transportUrl": "https://example.com/manifest.json", "manifest": { "id": "com.example", "version": "1.0.0", "name": "Theirs" }, "flags": { "protected": true } },
            ],
        }))
        .unwrap();
        assert_eq!(kept.addons.len(), 1);
        let [one, two] = kept.items.as_slice() else { panic!("{:?}", kept.items) };
        let (one, two) = if one.id == "tt1" { (one, two) } else { (two, one) };
        assert!(one.is_kept && !one.needs_episodes() && !two.is_kept && two.needs_episodes());
        assert_eq!(one.watched_with(None).unwrap()[0].position, 1.0);
        assert!(two.watched_with(None).unwrap().is_empty(), "nobody knows this episode");
        let _ = two;
        assert!(read(&json!({ "name": "other" })).is_none());
    }

    #[test]
    fn the_bits_say_which_episodes_were_seen() {
        let videos = episodes(10);
        let ids = |packed: &str| {
            seen_of(packed, &videos).map(|seen| seen.iter().map(|video| video.episode).collect::<Vec<_>>())
        };
        assert_eq!(ids(&packed("tt2:1:3", 3, &[0b101])), Some(vec![1, 3]));
        assert_eq!(ids(&packed("tt2:1:10", 10, &[0xff, 0b10])), Some(vec![1, 2, 3, 4, 5, 6, 7, 8, 10]));
        assert_eq!(ids(&packed("tt2:1:3", 2, &[0b11])), Some(vec![2, 3]), "one was added before them");
        assert_eq!(ids(&packed("tt2:9:9", 2, &[0b11])), None);
        assert_eq!(ids("nonsense"), None);
    }
}
