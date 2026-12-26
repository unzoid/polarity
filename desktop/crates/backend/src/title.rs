//! What a card knows about a film or a show, wherever it comes from.

use crate::downloads::Download;
use crate::marks::Marked;
use crate::memory::AnimeNames;
use crate::say;
use polar_addon::MetaPreview;
pub use polar_addon::{Meta, Person, Video};
use polar_anime::AnimeItem;
use polar_app::playlists::PlaylistItem;
pub use polar_index::PersonPage;
use polar_library::{LibraryItem, Progress};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Movie,
    Series,
}

impl Kind {
    /// What add-ons and the index call it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "series",
        }
    }

    pub fn of(name: &str) -> Self {
        if name == "movie" { Self::Movie } else { Self::Series }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Title {
    pub kind: Kind,
    /// `tt…`, `tmdb:…`, `kitsu:…` or `mal:…`. Stays the same while more is learned about the title.
    pub id: String,
    /// Its IMDb id, by which episodes and sources are asked.
    pub imdb: Option<String>,
    pub tmdb: Option<u64>,
    pub name: String,
    pub year: Option<u16>,
    /// Out of 10.
    pub rating: Option<f32>,
    pub genres: Vec<String>,
    pub overview: Option<String>,
    pub certification: Option<String>,
    /// Pictures to fill a wide card with, the best first. The later ones are for when it is missing.
    pub wide: Vec<String>,
    pub logo: Option<String>,
    pub anime: bool,
    /// Such as `Episode 5`, for what airs these days.
    pub note: Option<String>,
    /// When the next episode of an anime comes out, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub airs: Option<u64>,
    /// Its name is in the language somebody chose, so no logo in another one takes its place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_written: bool,
    /// The season to begin with, for anime that is listed season by season.
    #[serde(default)]
    pub season: Option<u32>,
}

/// What a second look at a title adds to what its list said.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Art {
    pub imdb: Option<String>,
    pub tmdb: Option<u64>,
    pub wide: Option<String>,
    pub logo: Option<String>,
    pub certification: Option<String>,
}

/// Compact stack key for art lookups, avoiding per-title heap allocation on TMDB and IMDb ids.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ArtKey {
    Tmdb { kind: Kind, id: u64 },
    Imdb { kind: Kind, bytes: [u8; 16], len: u8 },
    Other { kind: Kind, id: String },
}

impl ArtKey {
    pub(crate) fn from_parts(kind: Kind, tmdb: Option<u64>, imdb: Option<&str>) -> Option<Self> {
        if let Some(id) = tmdb {
            return Some(Self::Tmdb { kind, id });
        }
        let imdb = imdb?;
        if imdb.len() <= 16 {
            let mut bytes = [0u8; 16];
            bytes[..imdb.len()].copy_from_slice(imdb.as_bytes());
            Some(Self::Imdb { kind, bytes, len: imdb.len() as u8 })
        } else {
            Some(Self::Other { kind, id: imdb.to_owned() })
        }
    }

    pub(crate) fn from_preview(preview: &MetaPreview) -> Option<Self> {
        let kind = Kind::of(&preview.ty);
        let tmdb = preview.id.strip_prefix("tmdb:").and_then(|id| id.parse().ok());
        let imdb = preview.id.starts_with("tt").then_some(preview.id.as_str());
        Self::from_parts(kind, tmdb, imdb)
    }

    pub(crate) fn parse_stored(s: &str) -> Option<Self> {
        let (kind_str, rest) = s.split_once('/')?;
        let kind = Kind::of(kind_str);
        if let Some(tmdb) = rest.strip_prefix("tmdb:").and_then(|id| id.parse().ok()) {
            return Some(Self::Tmdb { kind, id: tmdb });
        }
        Self::from_parts(kind, None, Some(rest))
    }

    pub(crate) fn to_key_string(&self) -> String {
        ArtKeyDisplay(self).to_string()
    }
}

struct ArtKeyDisplay<'a>(&'a ArtKey);

impl std::fmt::Display for ArtKeyDisplay<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            ArtKey::Tmdb { kind, id } => write!(f, "{}/tmdb:{id}", kind.name()),
            ArtKey::Imdb { kind, bytes, len } => {
                let id = std::str::from_utf8(&bytes[..usize::from(*len)]).unwrap_or_default();
                write!(f, "{}/{id}", kind.name())
            }
            ArtKey::Other { kind, id } => write!(f, "{}/{id}", kind.name()),
        }
    }
}

impl Serialize for ArtKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&ArtKeyDisplay(self))
    }
}

impl<'de> Deserialize<'de> for ArtKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse_stored(&s).ok_or_else(|| serde::de::Error::custom("invalid art key"))
    }
}

fn imdb_id(id: &str) -> Option<String> {
    id.starts_with("tt").then(|| id.to_owned())
}

/// The picture of a film or a show at metahub, which is there for most of them.
pub(crate) fn metahub(kind: &str, imdb: &str) -> String {
    format!("https://images.metahub.space/{kind}/medium/{imdb}/img")
}

impl Title {
    /// Upright pictures of it, the best one first.
    pub fn posters(&self) -> Vec<String> {
        let upright = self.imdb.as_deref().map(|imdb| metahub("poster", imdb));
        upright.into_iter().chain(self.wide.iter().rev().cloned()).collect()
    }

    pub fn from_preview(preview: MetaPreview) -> Self {
        let imdb = imdb_id(&preview.id);
        let from_metahub = |kind| imdb.as_deref().map(|imdb| metahub(kind, imdb));
        let mut wide: Vec<_> =
            [preview.background, from_metahub("background"), preview.poster].into_iter().flatten().collect();
        wide.dedup();
        Self {
            kind: Kind::of(&preview.ty),
            logo: preview.logo.or_else(|| from_metahub("logo")),
            wide,
            tmdb: preview.id.strip_prefix("tmdb:").and_then(|id| id.parse().ok()),
            name: preview.name,
            year: preview.release_info.as_deref().and_then(|info| info.get(..4)?.parse().ok()),
            rating: preview
                .imdb_rating
                .as_deref()
                .and_then(|rating| rating.parse().ok())
                .filter(|rating| *rating > 0.0),
            genres: preview.genres,
            overview: preview.description.filter(|text| !text.trim().is_empty()),
            certification: preview.certification,
            anime: false,
            note: None,
            airs: None,
            is_written: false,
            season: None,
            id: preview.id,
            imdb,
        }
    }

    pub fn from_anime(item: AnimeItem, names: AnimeNames) -> Self {
        let name = match names {
            AnimeNames::English => None,
            AnimeNames::Romaji => item.titles.romaji,
            AnimeNames::Japanese => item.titles.native,
        };
        let mut wide: Vec<_> = [item.background, item.poster_fallback, item.poster].into_iter().flatten().collect();
        wide.dedup();
        let note = item
            .airing
            .as_ref()
            .and_then(|airing| airing.episode)
            .map(|episode| say!("Episode {episode}"; episode = episode));
        Self {
            kind: Kind::of(&item.ty),
            imdb: imdb_id(&item.id),
            tmdb: item.tmdb_id.map(u64::from),
            id: item.id,
            is_written: name.is_some(),
            logo: item.logo.filter(|_| name.is_none()),
            name: name.unwrap_or(item.name),
            year: item.year,
            rating: item.score.filter(|score| *score > 0.0),
            genres: item.genres,
            overview: item.description.filter(|text| !text.trim().is_empty()),
            certification: item.certification,
            wide,
            anime: true,
            note,
            airs: item.airing.map(|airing| airing.airing_at).filter(|at| *at > 0),
            season: item.season_hint,
        }
    }

    /// Something that was begun, as it was kept with how far it got.
    pub fn from_progress(progress: &Progress) -> Self {
        if let Some(path) = crate::files::path_of(&progress.meta_id) {
            return Self::of_file(path);
        }
        Self::kept(
            &progress.ty,
            &progress.meta_id,
            &progress.name,
            [progress.background.clone(), progress.poster.clone()],
        )
    }

    pub fn from_library(item: &LibraryItem) -> Self {
        Self::kept(&item.ty, &item.id, &item.name, [None, item.poster.clone()])
    }

    pub fn from_mark(id: &str, title: &Marked) -> Self {
        let kept = Self::kept(title.kind.name(), id, &title.name, [None, title.art.clone()]);
        Self { anime: title.anime || kept.anime, ..kept }
    }

    pub fn from_playlist(item: &PlaylistItem) -> Self {
        Self::kept(&item.ty, &item.id, item.name.as_deref().unwrap_or_default(), [None, item.poster.clone()])
    }

    pub fn from_download(item: &Download) -> Self {
        let title = Self::kept(&item.ty, &item.meta_id, &item.name, [item.background.clone(), item.poster.clone()]);
        Self { logo: item.logo.clone().or(title.logo), ..title }
    }

    fn kept(ty: &str, id: &str, name: &str, [background, poster]: [Option<String>; 2]) -> Self {
        let imdb = imdb_id(id);
        let from_metahub = |kind| imdb.as_deref().map(|imdb| metahub(kind, imdb));
        let mut wide: Vec<_> = [background, from_metahub("background"), poster].into_iter().flatten().collect();
        wide.dedup();
        Self {
            kind: Kind::of(ty),
            logo: from_metahub("logo"),
            wide,
            tmdb: id.strip_prefix("tmdb:").and_then(|id| id.parse().ok()),
            anime: id.starts_with("kitsu:") || id.starts_with("mal:") || id.starts_with("anilist:"),
            name: name.to_owned(),
            id: id.to_owned(),
            imdb,
            year: None,
            rating: None,
            genres: Vec::new(),
            overview: None,
            certification: None,
            note: None,
            airs: None,
            is_written: false,
            season: None,
        }
    }

    /// What it is asked for by. Two lists can have the same title under different ids.
    pub fn art_key(&self) -> Option<String> {
        self.art_key_compact().map(|key| key.to_key_string())
    }

    pub(crate) fn art_key_compact(&self) -> Option<ArtKey> {
        ArtKey::from_parts(self.kind, self.tmdb, self.imdb.as_deref())
    }

    pub fn learn(&mut self, art: &Art) {
        if let Some(imdb) = art.imdb.as_deref().filter(|value| self.imdb.as_deref() != Some(*value)) {
            self.imdb = Some(imdb.to_owned());
        }
        self.tmdb = art.tmdb.or(self.tmdb);
        if let Some(logo) = art.logo.as_deref().filter(|value| !self.is_written && self.logo.as_deref() != Some(*value))
        {
            self.logo = Some(logo.to_owned());
        }
        if let Some(certification) =
            art.certification.as_deref().filter(|value| self.certification.as_deref() != Some(*value))
        {
            self.certification = Some(certification.to_owned());
        }
        if let Some(wide) = art.wide.as_deref().filter(|value| self.wide.first().map(String::as_str) != Some(*value)) {
            self.wide.retain(|known| known != wide);
            self.wide.insert(0, wide.to_owned());
        }
    }
}

/// Reads `142 min`, `2h 22min` and the like.
pub fn minutes(text: &str) -> Option<f64> {
    let mut all = 0.0;
    let mut number = String::new();
    for letter in text.chars() {
        if letter.is_ascii_digit() {
            number.push(letter);
        } else if !number.is_empty() && !letter.is_whitespace() {
            let value: f64 = number.parse().ok()?;
            all += if letter == 'h' { 60.0 * value } else { value };
            number.clear();
        }
    }
    if let Ok(value) = number.parse::<f64>() {
        all += value;
    }
    (all > 0.0).then_some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_somebody_chose_is_not_covered_by_a_logo() {
        let art = Art { logo: Some("logo".into()), certification: Some("16".into()), ..Art::default() };
        for is_written in [false, true] {
            let mut title = Title { is_written, ..Title::of_file("a.mkv".as_ref()) };
            title.learn(&art);
            assert_eq!(title.logo.is_none(), is_written);
            assert_eq!(title.certification.as_deref(), Some("16"));
        }
    }
}
