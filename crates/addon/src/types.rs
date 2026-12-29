use serde::{Deserialize, Serialize};

/// `movie` | `series` — kept as a string on the wire, as addons may add others.
pub type ContentType = String;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default)]
    pub resources: Vec<ManifestResource>,
    #[serde(default)]
    pub types: Vec<ContentType>,
    #[serde(default)]
    pub catalogs: Vec<ManifestCatalog>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_prefixes: Option<Vec<String>>,
    /// `None` only for manifests stored before hints were kept; the app
    /// refetches those once.
    #[serde(default)]
    pub behavior_hints: Option<BehaviorHints>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BehaviorHints {
    /// The addon serves a settings page at `<base>/configure`.
    #[serde(default)]
    pub configurable: bool,
    #[serde(default)]
    pub configuration_required: bool,
}

impl Manifest {
    /// Whether this addon claims to serve `resource` for `ty` / `id`.
    pub fn serves(&self, resource: &str, ty: &str, id: &str) -> bool {
        self.resources.iter().any(|r| match r {
            ManifestResource::Name(name) => {
                name == resource && self.types.iter().any(|t| t == ty) && prefix_match(self.id_prefixes.as_deref(), id)
            }
            ManifestResource::Full { name, types, id_prefixes } => {
                let effective_types = types.as_deref().filter(|t| !t.is_empty()).unwrap_or(&self.types);
                let effective_prefixes =
                    id_prefixes.as_deref().filter(|p| !p.is_empty()).or(self.id_prefixes.as_deref());
                name == resource && effective_types.iter().any(|t| t == ty) && prefix_match(effective_prefixes, id)
            }
        })
    }
}

fn prefix_match(prefixes: Option<&[String]>, id: &str) -> bool {
    prefixes.is_none_or(|p| p.is_empty() || p.iter().any(|p| id.starts_with(p.as_str())))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ManifestResource {
    Name(String),
    #[serde(rename_all = "camelCase")]
    Full {
        name: String,
        #[serde(default)]
        types: Option<Vec<ContentType>>,
        #[serde(default)]
        id_prefixes: Option<Vec<String>>,
    },
}

/// A list of titles an addon serves (`catalog` resource), with the extra
/// arguments it takes: `genre` (with its options), `skip` (paging), `search`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "RawManifestCatalog")]
pub struct ManifestCatalog {
    #[serde(rename = "type")]
    pub ty: ContentType,
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<CatalogExtra>,
}

impl ManifestCatalog {
    /// The declared extra called `name`.
    pub fn extra(&self, name: &str) -> Option<&CatalogExtra> {
        self.extra.iter().find(|e| e.name == name)
    }

    /// Whether a request with these extra arguments is one this catalog
    /// declares: each name once and declared, every required one given.
    pub fn accepts(&self, args: &[(String, String)]) -> bool {
        let given = |name: &str| args.iter().filter(|(k, _)| k == name).count();
        args.iter().all(|(k, _)| self.extra(k).is_some() && given(k) == 1)
            && self.extra.iter().filter(|e| e.is_required).all(|e| given(&e.name) == 1)
    }
}

/// A catalog as manifests write it: `extra`, or the older `extraSupported` /
/// `extraRequired` name lists, which become `extra` entries.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawManifestCatalog {
    #[serde(rename = "type")]
    ty: ContentType,
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    extra: Vec<CatalogExtra>,
    #[serde(default)]
    extra_supported: Vec<String>,
    #[serde(default)]
    extra_required: Vec<String>,
}

impl From<RawManifestCatalog> for ManifestCatalog {
    fn from(raw: RawManifestCatalog) -> Self {
        let mut extra = raw.extra;
        if extra.is_empty() {
            let names = raw.extra_required.iter().chain(&raw.extra_supported);
            for name in names {
                if !extra.iter().any(|e: &CatalogExtra| &e.name == name) {
                    let is_required = raw.extra_required.contains(name);
                    extra.push(CatalogExtra { name: name.clone(), options: None, is_required });
                }
            }
        }
        Self { ty: raw.ty, id: raw.id, name: raw.name, extra }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogExtra {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_required: bool,
}

/// A catalog row item.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaPreview {
    pub id: String,
    #[serde(rename = "type")]
    pub ty: ContentType,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// All of the title's logos, `logo` first, when the source has several
    /// (TMDB): the app chooses the one that reads on the backdrop (#215).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logos: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_info: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imdb_rating: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    /// The age rating ("PG-13", "TV-14", "12") for the metadata language's region, else the US one,
    /// where the source has it (TMDB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certification: Option<String>,
}

/// Optional context for a result from a self-hosted Polarity catalog.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Connection {
    pub kind: String,
    pub value: String,
}

/// Other add-on clients can read just the standard `metas` part of this page.
#[derive(Default, Serialize, Deserialize)]
pub struct IndexPage {
    pub metas: Vec<MetaPreview>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub reasons: std::collections::HashMap<String, Connection>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub runtimes: std::collections::HashMap<String, String>,
}

/// Full detail for one title, including its episodes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    #[serde(flatten)]
    pub preview: MetaPreview,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cast: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub director: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailer_yt_id: Option<String>,
    /// Where `trailer_yt_id` comes from: `"tmdb"` when TMDB's videos chose it
    /// (played before IMDb's file), none for an addon's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailer_source: Option<String>,
    /// Episodes (series) — empty for movies.
    #[serde(default)]
    pub videos: Vec<Video>,
    /// The cast with their roles and photos, where the source has them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<Person>,
    /// Everything else worth knowing, for the title's Details.
    #[serde(default)]
    pub details: MetaDetails,
    /// Directors, creators and writers, `character` holding the job, where the source names them by id (TMDB),
    /// so their names can open their pages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crew: Vec<Person>,
    /// The title's other videos (featurettes, clips, further trailers), official ones first. YouTube only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extras: Vec<Extra>,
}

/// One of a title's other videos, played in the trailer player.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Extra {
    pub name: String,
    /// What it is, as TMDB says: "Featurette", "Behind the Scenes", "Clip", "Bloopers", "Teaser", "Trailer"…
    pub kind: String,
    /// The YouTube video id.
    pub key: String,
}

/// One cast member.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<String>,
    /// Portrait URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<String>,
    /// TMDB's id for the person, where the source is TMDB: their page opens from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb_id: Option<u64>,
}

/// A movie franchise / collection from TMDB (`belongs_to_collection`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionInfo {
    pub id: u64,
    pub name: String,
}

/// The fine print about a title. Every field is optional: sources differ.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MetaDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tagline: Option<String>,
    /// "Returning Series", "Ended", "Released"…
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Full release (or first air) date, `YYYY-MM-DD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub countries: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// The language it was made in (ISO 639-1, e.g. `ja`), when the source says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_language: Option<String>,
    /// The title in its original language, when the source says (e.g. TMDB `original_title` / `original_name`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_title: Option<String>,
    /// What it is called in other countries and languages, when the source says.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub other_titles: Vec<String>,
    /// Networks for a show, studios for a movie.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub studios: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub writers: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub awards: Option<String>,
    /// US dollars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revenue: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seasons: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episodes: Option<u32>,
    /// Number of IMDb / TMDB votes behind the rating.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub votes: Option<u64>,
    /// TMDB id, for links.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmdb_id: Option<u64>,
    /// Movie collection / franchise (TMDB `belongs_to_collection`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection: Option<CollectionInfo>,
}

/// One episode. `id` follows the Stremio convention `tt…:season:episode`,
/// which is what stream addons key on.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Video {
    pub id: String,
    pub title: String,
    pub season: u32,
    pub episode: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Stream {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yt_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_url: Option<String>,
    /// A torrent: its info hash, the file to play (`fileIdx`, 0-based) and
    /// `sources` (`tracker:<url>`, `dht:<hash>`). Played by `polar_torrent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_idx: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sources: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behavior_hints: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "camelCase")]
enum StreamField {
    Url,
    YtId,
    ExternalUrl,
    InfoHash,
    FileIdx,
    Sources,
    Name,
    Title,
    Description,
    BehaviorHints,
    #[serde(other)]
    Ignore,
}

fn trim_non_empty(v: String) -> Option<String> {
    let trimmed = v.trim();
    if trimmed.is_empty() {
        None
    } else if trimmed.len() == v.len() {
        Some(v)
    } else {
        Some(trimmed.to_owned())
    }
}

struct TrimmedOptString(Option<String>);

impl<'de> Deserialize<'de> for TrimmedOptString {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = TrimmedOptString;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an optional string")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                let t = v.trim();
                Ok(TrimmedOptString((!t.is_empty()).then(|| t.to_owned())))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(TrimmedOptString(trim_non_empty(v)))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(TrimmedOptString(None))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(TrimmedOptString(None))
            }
            fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                TrimmedOptString::deserialize(d)
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(TrimmedOptString(None))
            }
            fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(TrimmedOptString(None))
            }
            fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(TrimmedOptString(None))
            }
            fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(TrimmedOptString(None))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(TrimmedOptString(None))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?.is_some() {}
                Ok(TrimmedOptString(None))
            }
        }
        deserializer.deserialize_any(V)
    }
}

struct LooseOptString(Option<String>);

impl<'de> Deserialize<'de> for LooseOptString {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = LooseOptString;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a string, number, or null")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(LooseOptString((!v.is_empty()).then(|| v.to_owned())))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(LooseOptString((!v.is_empty()).then_some(v)))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(LooseOptString(Some(v.to_string())))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(LooseOptString(Some(v.to_string())))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(LooseOptString(v.is_finite().then(|| v.to_string())))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(LooseOptString(None))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(LooseOptString(None))
            }
            fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                LooseOptString::deserialize(d)
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(LooseOptString(None))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(LooseOptString(None))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?.is_some() {}
                Ok(LooseOptString(None))
            }
        }
        deserializer.deserialize_any(V)
    }
}

struct LenientFileIdx(Option<u32>);

fn parse_non_neg_u32_f64(v: f64) -> Option<u32> {
    if v.is_finite() && v >= 0.0 && v <= u32::MAX as f64 && v.fract() == 0.0 {
        Some(v as u32)
    } else {
        None
    }
}

impl<'de> Deserialize<'de> for LenientFileIdx {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = LenientFileIdx;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a non-negative integer, numeric string, or null")
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(LenientFileIdx(u32::try_from(v).ok()))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(LenientFileIdx(u32::try_from(v).ok()))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(LenientFileIdx(parse_non_neg_u32_f64(v)))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                let t = v.trim();
                let parsed = t.parse::<u32>().ok().or_else(|| t.parse::<f64>().ok().and_then(parse_non_neg_u32_f64));
                Ok(LenientFileIdx(parsed))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(LenientFileIdx(None))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(LenientFileIdx(None))
            }
            fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                LenientFileIdx::deserialize(d)
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(LenientFileIdx(None))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(LenientFileIdx(None))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?.is_some() {}
                Ok(LenientFileIdx(None))
            }
        }
        deserializer.deserialize_any(V)
    }
}

struct LenientSources(Option<Vec<String>>);

impl<'de> Deserialize<'de> for LenientSources {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = LenientSources;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an optional array of strings")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(64));
                while let Some(item) = seq.next_element::<TrimmedOptString>()? {
                    if let Some(s) = item.0 {
                        out.push(s);
                    }
                }
                Ok(LenientSources((!out.is_empty()).then_some(out)))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(LenientSources(None))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(LenientSources(None))
            }
            fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                LenientSources::deserialize(d)
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(LenientSources(None))
            }
            fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(LenientSources(None))
            }
            fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(LenientSources(None))
            }
            fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(LenientSources(None))
            }
            fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(LenientSources(None))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?.is_some() {}
                Ok(LenientSources(None))
            }
        }
        deserializer.deserialize_any(V)
    }
}

fn deserialize_stream_map<'de, A: serde::de::MapAccess<'de>>(mut map: A) -> Result<Stream, A::Error> {
    let mut s = Stream::default();
    while let Some(field) = map.next_key::<StreamField>()? {
        match field {
            StreamField::Url => s.url = map.next_value::<TrimmedOptString>()?.0,
            StreamField::YtId => s.yt_id = map.next_value::<TrimmedOptString>()?.0,
            StreamField::ExternalUrl => s.external_url = map.next_value::<TrimmedOptString>()?.0,
            StreamField::InfoHash => s.info_hash = map.next_value::<TrimmedOptString>()?.0,
            StreamField::FileIdx => s.file_idx = map.next_value::<LenientFileIdx>()?.0,
            StreamField::Sources => s.sources = map.next_value::<LenientSources>()?.0,
            StreamField::Name => s.name = map.next_value::<LooseOptString>()?.0,
            StreamField::Title => s.title = map.next_value::<LooseOptString>()?.0,
            StreamField::Description => s.description = map.next_value::<LooseOptString>()?.0,
            StreamField::BehaviorHints => s.behavior_hints = map.next_value::<Option<serde_json::Value>>()?,
            StreamField::Ignore => {
                let _ = map.next_value::<serde::de::IgnoredAny>()?;
            }
        }
    }
    Ok(s)
}

impl<'de> Deserialize<'de> for Stream {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Stream;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a stream object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                deserialize_stream_map(map)
            }
        }
        deserializer.deserialize_map(V)
    }
}

struct LenientStreamEntry(Option<Stream>);

impl<'de> Deserialize<'de> for LenientStreamEntry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = LenientStreamEntry;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a stream object or ignorable value")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                Ok(LenientStreamEntry(Some(deserialize_stream_map(map)?)))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(LenientStreamEntry(None))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(LenientStreamEntry(None))
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(LenientStreamEntry(None))
            }
            fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(LenientStreamEntry(None))
            }
            fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(LenientStreamEntry(None))
            }
            fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(LenientStreamEntry(None))
            }
            fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(LenientStreamEntry(None))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(LenientStreamEntry(None))
            }
        }
        deserializer.deserialize_any(V)
    }
}

fn de_lenient_streams<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Stream>, D::Error> {
    struct V;
    impl<'de> serde::de::Visitor<'de> for V {
        type Value = Vec<Stream>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an array of streams or null")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(1024));
            while let Some(entry) = seq.next_element::<LenientStreamEntry>()? {
                if let Some(stream) = entry.0 {
                    out.push(stream);
                }
            }
            Ok(out)
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }
        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }
        fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            de_lenient_streams(d)
        }
    }
    deserializer.deserialize_any(V)
}

fn de_opt_u64<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    struct V;
    impl<'de> serde::de::Visitor<'de> for V {
        type Value = Option<u64>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an optional unsigned integer")
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(u64::try_from(v).ok())
        }
        fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
            Ok((v.is_finite() && v >= 0.0 && v <= u64::MAX as f64 && v.fract() == 0.0).then_some(v as u64))
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.trim().parse::<u64>().ok())
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            de_opt_u64(d)
        }
        fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }
    deserializer.deserialize_any(V)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogResponse {
    pub metas: Vec<MetaPreview>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetaResponse {
    pub meta: Meta,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamsResponse {
    #[serde(default, deserialize_with = "de_lenient_streams")]
    pub streams: Vec<Stream>,
    #[serde(default, deserialize_with = "de_opt_u64", skip_serializing_if = "Option::is_none")]
    pub cache_max_age: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_u64", skip_serializing_if = "Option::is_none")]
    pub stale_revalidate: Option<u64>,
}

fn de_null_string<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

fn de_lenient_subtitles<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Subtitle>, D::Error> {
    struct V;
    impl<'de> serde::de::Visitor<'de> for V {
        type Value = Vec<Subtitle>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an array of subtitles or null")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(1024));
            while let Some(raw) = seq.next_element::<serde_json::Value>()? {
                if let Ok(mut sub) = serde_json::from_value::<Subtitle>(raw) {
                    let trimmed = sub.url.trim();
                    if let Ok(parsed) = reqwest::Url::parse(trimmed) {
                        if matches!(parsed.scheme(), "http" | "https")
                            && parsed.username().is_empty()
                            && parsed.password().is_none()
                            && !crate::net_guard::is_always_blocked_url(&parsed)
                        {
                            if trimmed.len() != sub.url.len() {
                                sub.url = trimmed.to_owned();
                            }
                            out.push(sub);
                        }
                    }
                }
            }
            Ok(out)
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }
        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }
        fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            de_lenient_subtitles(d)
        }
    }
    deserializer.deserialize_any(V)
}

/// An external subtitle file offered by a `subtitles` addon (e.g. OpenSubtitles).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Subtitle {
    #[serde(default, deserialize_with = "de_null_string")]
    pub id: String,
    pub url: String,
    /// ISO 639-2 (`eng`) or 639-1 (`en`), as the addon provides it; empty when it gives none
    /// (one such entry used to fail the whole list).
    #[serde(default, deserialize_with = "de_null_string")]
    pub lang: String,
}

/// What a subtitles request says about the video playing, from its stream's
/// `behaviorHints` (`videoSize`, `filename`). Empty when nothing is playing yet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoFile {
    pub size: Option<u64>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubtitlesResponse {
    #[serde(default, deserialize_with = "de_lenient_subtitles")]
    pub subtitles: Vec<Subtitle>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog(json: &str) -> ManifestCatalog {
        let m: Manifest =
            serde_json::from_str(&format!(r#"{{"id":"a","version":"1","name":"A","catalogs":[{json}]}}"#)).unwrap();
        m.catalogs.into_iter().next().unwrap()
    }

    #[test]
    fn catalog_extras_and_legacy_lists_normalise() {
        let c = catalog(
            r#"{"type":"movie","id":"picks","name":"Picks","extra":[{"name":"genre","options":["Drama","Comedy"],"isRequired":true},{"name":"skip"}]}"#,
        );
        let genre = c.extra("genre").unwrap();
        assert!(genre.is_required);
        assert_eq!(genre.options.as_deref(), Some(&["Drama".to_string(), "Comedy".to_string()][..]));
        assert!(!c.extra("skip").unwrap().is_required && c.extra("search").is_none());

        let legacy =
            catalog(r#"{"type":"series","id":"s","extraSupported":["search","skip"],"extraRequired":["search"]}"#);
        let names: Vec<_> = legacy.extra.iter().map(|e| (e.name.as_str(), e.is_required)).collect();
        assert_eq!(names, [("search", true), ("skip", false)]);
        assert!(legacy.name.is_none());

        let both = catalog(r#"{"type":"movie","id":"m","extra":[{"name":"skip"}],"extraRequired":["search"]}"#);
        assert_eq!(both.extra.len(), 1);
        assert_eq!(both.extra[0].name, "skip");

        let ser = catalog(r#"{"type":"movie","id":"m","extraSupported":["skip"]}"#);
        assert_eq!(
            serde_json::to_value(&ser).unwrap(),
            serde_json::json!({"type":"movie","id":"m","name":null,"extra":[{"name":"skip"}]})
        );
    }

    #[test]
    fn a_request_takes_only_declared_extras_and_every_required_one() {
        let c = catalog(r#"{"type":"movie","id":"m","extra":[{"name":"genre","isRequired":true},{"name":"skip"}]}"#);
        let args =
            |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        for (pairs, ok, msg) in [
            (&[("genre", "Drama")][..], true, "required given"),
            (&[("genre", "Drama"), ("skip", "100")], true, "required + optional"),
            (&[], false, "genre is required"),
            (&[("genre", "Drama"), ("search", "x")], false, "search isn't declared"),
            (&[("genre", "Drama"), ("genre", "Comedy")], false, "each name once"),
        ] {
            assert_eq!(c.accepts(&args(pairs)), ok, "{msg}");
        }
    }

    #[test]
    fn manifest_serves_treats_empty_id_prefixes_and_resource_types_as_unrestricted_or_inherited() {
        let m: Manifest = serde_json::from_str(
            r#"{
                "id": "org.example.addona",
                "version": "1.0.0",
                "name": "AddonA",
                "types": ["movie", "series"],
                "idPrefixes": [],
                "resources": [
                    "stream",
                    {"name": "meta", "types": [], "idPrefixes": []}
                ]
            }"#,
        )
        .unwrap();
        assert!(m.serves("stream", "movie", "tt0000001"));
        assert!(m.serves("stream", "series", "kitsu:12:5"));
        assert!(m.serves("meta", "series", "custom:99"));
        assert!(!m.serves("meta", "channel", "tt0000001"));

        let inherited: Manifest = serde_json::from_str(
            r#"{
                "id": "org.example.addonb",
                "version": "1.0.0",
                "name": "AddonB",
                "types": ["movie"],
                "idPrefixes": ["tt"],
                "resources": [{"name": "stream", "types": [], "idPrefixes": []}]
            }"#,
        )
        .unwrap();
        assert!(inherited.serves("stream", "movie", "tt0000001"));
        assert!(!inherited.serves("stream", "movie", "kitsu:12"));
        assert!(!inherited.serves("stream", "series", "tt0000001"));
    }

    #[test]
    fn lenient_streams_response_tolerates_nulls_bad_items_loose_fields_and_cache_hints() {
        let null_streams: StreamsResponse = serde_json::from_str(r#"{"streams": null}"#).unwrap();
        assert!(null_streams.streams.is_empty());

        let missing_streams: StreamsResponse = serde_json::from_str(r#"{}"#).unwrap();
        assert!(missing_streams.streams.is_empty());

        let mixed = r#"{
            "cacheMaxAge": 180,
            "staleRevalidate": 1200,
            "streams": [
                null,
                "not-an-object",
                42,
                [1, 2],
                {
                    "url": "   ",
                    "infoHash": "0123456789abcdef0123456789abcdef01234567",
                    "fileIdx": "0",
                    "sources": [null, "tracker:udp://tracker.example.invalid:1337/announce", 123],
                    "name": 1080,
                    "title": "Silver.Harbor.S01E01.1080p.mkv"
                },
                {
                    "url": "https://cdn.example.invalid/video.mkv",
                    "fileIdx": -1,
                    "externalUrl": "  ",
                    "ytId": "",
                    "title": 2160
                },
                {
                    "infoHash": "abcdef0123456789abcdef0123456789abcdef01",
                    "fileIdx": 2.0,
                    "name": "AddonA"
                }
            ]
        }"#;
        let parsed: StreamsResponse = serde_json::from_str(mixed).unwrap();
        assert_eq!(parsed.cache_max_age, Some(180));
        assert_eq!(parsed.stale_revalidate, Some(1200));
        assert_eq!(parsed.streams.len(), 3);

        assert_eq!(parsed.streams[0].url, None);
        assert_eq!(parsed.streams[0].info_hash.as_deref(), Some("0123456789abcdef0123456789abcdef01234567"));
        assert_eq!(parsed.streams[0].file_idx, Some(0));
        assert_eq!(
            parsed.streams[0].sources.as_deref(),
            Some(&["tracker:udp://tracker.example.invalid:1337/announce".to_string()][..])
        );
        assert_eq!(parsed.streams[0].name.as_deref(), Some("1080"));

        assert_eq!(parsed.streams[1].url.as_deref(), Some("https://cdn.example.invalid/video.mkv"));
        assert_eq!(parsed.streams[1].file_idx, None);
        assert_eq!(parsed.streams[1].external_url, None);
        assert_eq!(parsed.streams[1].yt_id, None);
        assert_eq!(parsed.streams[1].title.as_deref(), Some("2160"));

        assert_eq!(parsed.streams[2].file_idx, Some(2));
    }

    #[test]
    fn subtitles_response_tolerates_nulls_and_malformed_entries() {
        let null_list: SubtitlesResponse = serde_json::from_str(r#"{"subtitles":null}"#).unwrap();
        assert!(null_list.subtitles.is_empty());

        let mixed = r#"{
            "subtitles": [
                null,
                "bad",
                {"id": null, "url": "https://subs.example.invalid/a.vtt", "lang": null},
                {"id": "missing-url"},
                {"id": "null-url", "url": null, "lang": "eng"},
                {"id": "empty-url", "url": "   ", "lang": "eng"},
                {"id": "file-url", "url": "file:///etc/passwd", "lang": "eng"},
                {"id": "imds-url", "url": "http://169.254.169.254/latest/meta-data/", "lang": "eng"},
                {"id": "imds-v6", "url": "http://[fd00:ec2::254]/latest/meta-data/", "lang": "eng"},
                {"id": "creds-url", "url": "https://user:pass@subs.example.invalid/c.srt", "lang": "eng"},
                {"id": "2", "url": "https://subs.example.invalid/b.srt", "lang": "eng"}
            ]
        }"#;
        let parsed: SubtitlesResponse = serde_json::from_str(mixed).unwrap();
        assert_eq!(parsed.subtitles.len(), 2);
        assert_eq!((parsed.subtitles[0].id.as_str(), parsed.subtitles[0].lang.as_str()), ("", ""));
        assert_eq!(parsed.subtitles[0].url, "https://subs.example.invalid/a.vtt");
        assert_eq!((parsed.subtitles[1].id.as_str(), parsed.subtitles[1].lang.as_str()), ("2", "eng"));
    }
}
