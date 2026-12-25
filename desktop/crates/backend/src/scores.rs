//! What others think of a title, and pictures of a film for its timeline. Both come from services that want
//! a key of the user's own.

use crate::backend::{Backend, Settings};
use crate::title::Kind;
use crate::words::t;
use polar_app::ratings::Ratings;
use polar_app::seekr::{Cue, PreviewTrack};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Keyed {
    MdbList,
    Omdb,
    Seekr,
}

impl Keyed {
    pub const ALL: [Self; 3] = [Self::MdbList, Self::Omdb, Self::Seekr];

    pub fn name(self) -> &'static str {
        match self {
            Self::MdbList => "MDBList",
            Self::Omdb => "OMDb",
            Self::Seekr => "Seekr",
        }
    }

    /// Where one gets a key.
    pub fn page(self) -> &'static str {
        match self {
            Self::MdbList => "https://mdblist.com/preferences/",
            Self::Omdb => "https://www.omdbapi.com/apikey.aspx",
            Self::Seekr => "https://seekr.tv",
        }
    }

    fn slot(self, settings: &mut Settings) -> &mut Option<String> {
        match self {
            Self::MdbList => &mut settings.mdblist_key,
            Self::Omdb => &mut settings.omdb_key,
            Self::Seekr => &mut settings.seekr_key,
        }
    }

    pub fn is_set(self, settings: &Settings) -> bool {
        let key = match self {
            Self::MdbList => &settings.mdblist_key,
            Self::Omdb => &settings.omdb_key,
            Self::Seekr => &settings.seekr_key,
        };
        key.as_deref().is_some_and(|key| !key.trim().is_empty())
    }
}

/// Who gives a score.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Judge {
    Critics,
    Audience,
    Metacritic,
    Imdb,
    Letterboxd,
    Trakt,
    Tmdb,
    MyAnimeList,
}

impl Judge {
    pub const ALL: [Self; 8] = [
        Self::Critics,
        Self::Audience,
        Self::Metacritic,
        Self::Imdb,
        Self::Letterboxd,
        Self::Trakt,
        Self::Tmdb,
        Self::MyAnimeList,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Critics => "Rotten Tomatoes",
            Self::Audience => t("Audience"),
            Self::Metacritic => "Metacritic",
            Self::Imdb => "IMDb",
            Self::Letterboxd => "Letterboxd",
            Self::Trakt => "Trakt",
            Self::Tmdb => "TMDB",
            Self::MyAnimeList => "MyAnimeList",
        }
    }

    /// Whether one of the services with a key knows it.
    pub fn is_known(self, settings: &Settings) -> bool {
        let by_omdb = matches!(self, Self::Critics | Self::Metacritic | Self::Imdb);
        Keyed::MdbList.is_set(settings) || by_omdb && Keyed::Omdb.is_set(settings)
    }

    pub fn is_shown(self, settings: &Settings) -> bool {
        let shown = &settings.ratings_providers;
        match self {
            Self::Critics => shown.rotten_tomatoes,
            Self::Audience => shown.audience,
            Self::Metacritic => shown.metacritic,
            Self::Imdb => shown.imdb,
            Self::Letterboxd => shown.letterboxd,
            Self::Trakt => shown.trakt,
            Self::Tmdb => shown.tmdb,
            Self::MyAnimeList => shown.mal,
        }
    }

    pub fn show(self, on: bool, settings: &mut Settings) {
        let shown = &mut settings.ratings_providers;
        let slot = match self {
            Self::Critics => &mut shown.rotten_tomatoes,
            Self::Audience => &mut shown.audience,
            Self::Metacritic => &mut shown.metacritic,
            Self::Imdb => &mut shown.imdb,
            Self::Letterboxd => &mut shown.letterboxd,
            Self::Trakt => &mut shown.trakt,
            Self::Tmdb => &mut shown.tmdb,
            Self::MyAnimeList => &mut shown.mal,
        };
        *slot = on;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub judge: Judge,
    pub value: String,
    /// The page of the title there.
    pub page: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scores {
    pub all: Vec<Score>,
    pub awards: Option<String>,
    pub age: Option<String>,
}

impl From<Ratings> for Scores {
    fn from(mut from: Ratings) -> Self {
        let percent = |value: Option<u32>| value.map(|value| format!("{value}%"));
        let all = Judge::ALL.into_iter().filter_map(|judge| {
            let (value, page) = match judge {
                Judge::Critics => (percent(from.rotten_tomatoes), "rottenTomatoes"),
                Judge::Audience => (percent(from.audience), "audience"),
                Judge::Metacritic => (from.metacritic.map(|value| value.to_string()), "metacritic"),
                Judge::Imdb => (from.imdb.map(|value| format!("{value:.1}")), "imdb"),
                Judge::Letterboxd => (from.letterboxd.map(|value| format!("{value:.1}")), "letterboxd"),
                Judge::Trakt => (percent(from.trakt), "trakt"),
                Judge::Tmdb => (percent(from.tmdb), "tmdb"),
                Judge::MyAnimeList => (from.mal.map(|value| format!("{value:.1}")), "mal"),
            };
            Some(Score {
                judge,
                value: value?,
                page: from.links.remove(page).filter(|page| page.starts_with("https://")),
            })
        });
        Self { all: all.collect(), awards: from.awards.take(), age: from.rated.take() }
    }
}

/// Pictures for the places of a film.
#[derive(Clone, Debug, Default)]
pub struct Previews {
    cues: Vec<Cue>,
    /// How much later something is in the file they were made from, in milliseconds.
    later: f64,
}

/// One of them: a part of a sheet with many.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub sheet: String,
    pub place: [u32; 4],
}

impl Previews {
    fn new(track: PreviewTrack, length: f64) -> Self {
        let mut cues: Vec<_> =
            track.cues.into_iter().filter(|cue| cue.w > 0 && cue.h > 0 && cue.sheet.starts_with("http")).collect();
        cues.sort_by_key(|cue| cue.start_ms);
        let later = if track.source_duration_ms > 0 { track.source_duration_ms as f64 - length * 1000.0 } else { 0.0 };
        Self { cues, later }
    }

    pub fn is_empty(&self) -> bool {
        self.cues.is_empty()
    }

    /// The one for `second`, or the nearest.
    pub fn at(&self, second: f64) -> Option<Preview> {
        let at = (second * 1000.0 + self.later).max(0.0) as u64;
        let after = self.cues.partition_point(|cue| cue.start_ms <= at);
        let cue = self.cues.get(after.saturating_sub(1))?;
        Some(Preview { sheet: cue.sheet.clone(), place: [cue.x, cue.y, cue.w, cue.h] })
    }
}

/// In builds for work on the app, what a service would answer can come from this computer.
pub(crate) fn stand_in(name: &str) -> Option<serde_json::Value> {
    if !cfg!(debug_assertions) {
        return None;
    }
    serde_json::from_slice(&std::fs::read(std::env::var_os(name)?).ok()?).ok()
}

fn cues(from: &serde_json::Value) -> PreviewTrack {
    let number = |value: &serde_json::Value| value.as_u64().unwrap_or(0);
    let cue = |cue: &serde_json::Value| Cue {
        start_ms: number(&cue[0]),
        end_ms: number(&cue[1]),
        sheet: cue[2].as_str().unwrap_or_default().to_owned(),
        x: number(&cue[3]) as u32,
        y: number(&cue[4]) as u32,
        w: number(&cue[5]) as u32,
        h: number(&cue[6]) as u32,
    };
    PreviewTrack { cues: from.as_array().into_iter().flatten().map(cue).collect(), source_duration_ms: 0 }
}

impl Backend {
    /// Whether anybody can be asked for scores.
    pub fn knows_scores(&self) -> bool {
        let settings = self.core.settings();
        Judge::ALL.iter().any(|judge| judge.is_known(&settings) && judge.is_shown(&settings))
    }

    /// What others think of the title with an id of IMDb.
    pub async fn scores(self: Arc<Self>, kind: Kind, id: String) -> Scores {
        if let Some(answer) = stand_in("POLARITY_SCORES") {
            let mut known = Ratings { awards: Some("Won 2 prizes.".into()), ..Ratings::default() };
            let whole = |name: &str| answer[name].as_u64().map(|value| value as u32);
            (known.rotten_tomatoes, known.audience, known.metacritic) =
                (whole("critics"), whole("audience"), whole("metacritic"));
            (known.trakt, known.tmdb) = (whole("trakt"), whole("tmdb"));
            (known.imdb, known.letterboxd) = (answer["imdb"].as_f64(), answer["letterboxd"].as_f64());
            polar_app::core::filter_ratings(&mut known, &self.core.settings().ratings_providers);
            return known.into();
        }
        self.core.ratings(&id, kind.name()).await.into()
    }

    /// The pictures for the timeline of a film of `length` seconds.
    pub async fn previews(self: Arc<Self>, video: String, length: f64) -> Previews {
        if let Some(answer) = stand_in("POLARITY_PREVIEWS") {
            return Previews::new(cues(&answer), length);
        }
        match self.core.seek_previews(&video, (length * 1000.0) as u64).await {
            Ok(track) => track.map(|track| Previews::new(track, length)).unwrap_or_default(),
            Err(error) => {
                tracing::info!("no pictures for the timeline: {error}");
                Previews::default()
            }
        }
    }

    /// Keeps a key if the service takes it. Without one it forgets the old one. Returns whether it is kept.
    pub async fn keep_key(self: Arc<Self>, of: Keyed, key: String) -> anyhow::Result<bool> {
        // A film that every service knows.
        const KNOWN: &str = "tt0111161";
        if !key.is_empty() {
            let works = match of {
                Keyed::MdbList => {
                    !Scores::from(self.core.ratings.get(KNOWN, "movie", Some(&key), None).await).all.is_empty()
                }
                Keyed::Omdb => {
                    !Scores::from(self.core.ratings.get(KNOWN, "movie", None, Some(&key)).await).all.is_empty()
                }
                Keyed::Seekr => self.core.seekr.validate(&key).await.map_err(anyhow::Error::msg)?.is_some(),
            };
            if !works {
                return Ok(false);
            }
        }
        self.change_settings(|settings| *of.slot(settings) = Some(key).filter(|key| !key.is_empty()))?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: u64, x: u32) -> Cue {
        Cue { start_ms: start, end_ms: start + 10_000, sheet: "https://a.example/1.jpg".into(), x, y: 0, w: 160, h: 90 }
    }

    #[test]
    fn a_time_has_the_picture_that_was_there_last() {
        let track = PreviewTrack { cues: vec![cue(10_000, 160), cue(0, 0), cue(20_000, 320)], source_duration_ms: 0 };
        let previews = Previews::new(track, 30.0);
        let at = |second| previews.at(second).unwrap().place[0];
        assert_eq!([at(0.0), at(9.9), at(10.0), at(25.0), at(99.0)], [0, 0, 160, 320, 320]);
        assert!(Previews::default().at(3.0).is_none());
    }

    #[test]
    fn another_cut_is_moved_to_where_it_belongs() {
        let track = PreviewTrack { cues: vec![cue(0, 0), cue(10_000, 160)], source_duration_ms: 35_000 };
        assert_eq!(
            Previews::new(track, 30.0).at(6.0).unwrap().place[0],
            160,
            "it is five seconds later in the other one"
        );
    }

    #[test]
    fn scores_are_written_as_their_sites_do() {
        let mut from = Ratings {
            rotten_tomatoes: Some(96),
            metacritic: Some(81),
            imdb: Some(8.0),
            letterboxd: Some(4.26),
            ..Ratings::default()
        };
        from.links.insert("imdb", "https://www.imdb.com/title/tt1/".into());
        from.links.insert("metacritic", "http://elsewhere.example/".into());
        let scores = Scores::from(from);
        let values: Vec<_> = scores.all.iter().map(|score| score.value.as_str()).collect();
        assert_eq!(values, ["96%", "81", "8.0", "4.3"]);
        assert_eq!(scores.all.iter().filter(|score| score.page.is_some()).count(), 1);
    }
}
