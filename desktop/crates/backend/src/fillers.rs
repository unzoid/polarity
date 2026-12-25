//! Episodes of an anime that the story can do without, or that only tell it again.

use crate::backend::Backend;
use crate::calendar::today;
use crate::marks::{Numbered, parts};
use crate::title::{Meta, Video};
use crate::words::t;
use futures::StreamExt as _;
use polar_anime::fillers::{EpisodeFlags, Source};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    Filler,
    Recap,
}

impl Extra {
    pub fn name(self) -> &'static str {
        match self {
            Self::Filler => t("Filler"),
            Self::Recap => t("Recap"),
        }
    }
}

/// By the ids of the episodes.
pub type Extras = HashMap<String, Extra>;

/// The next episode that is worth watching.
pub fn next_of_story<'a>(meta: &'a Meta, video: &str, extras: &Extras) -> Option<&'a Video> {
    let mut next = crate::library::next_video(meta, video)?;
    while extras.contains_key(&next.id) {
        next = crate::library::next_video(meta, &next.id)?;
    }
    Some(next)
}

fn extras(episodes: &[Numbered], flags: &EpisodeFlags) -> Extras {
    let by_whole = flags.source == Some(Source::AnimeFillerList);
    if flags.filler.len() + flags.recap.len() > 16 {
        let filler: HashSet<u32> = flags.filler.iter().copied().collect();
        let recap: HashSet<u32> = flags.recap.iter().copied().collect();
        return episodes
            .iter()
            .filter_map(|Numbered { video, own, whole, .. }| {
                // This list counts through all seasons.
                let number = if by_whole { whole } else { own };
                let extra = if filler.contains(number) {
                    Extra::Filler
                } else if recap.contains(number) {
                    Extra::Recap
                } else {
                    return None;
                };
                Some((video.clone(), extra))
            })
            .collect();
    }
    let all = episodes.iter().filter_map(|Numbered { video, own, whole, .. }| {
        // This list counts through all seasons.
        let number = if by_whole { whole } else { own };
        let extra = if flags.filler.contains(number) {
            Extra::Filler
        } else if flags.recap.contains(number) {
            Extra::Recap
        } else {
            return None;
        };
        Some((video.clone(), extra))
    });
    all.collect()
}

impl Backend {
    /// None for whatever is not an anime.
    pub async fn extras(self: Arc<Self>, id: String, meta: Meta) -> Extras {
        let show = self.core.anime_show_info(&id).await;
        if !show.is_anime {
            return Extras::new();
        }
        let names = [meta.preview.name.clone()];
        let asked = parts(&meta, &show.seasons, today()).into_iter().filter_map(|part| {
            let (core, names, mal) = (&self.core, &names, part.anime.mal?);
            Some(async move { extras(&part.episodes, &core.anime_episode_flags(mal, names).await) })
        });
        futures::stream::iter(asked).buffer_unordered(2).concat().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::Part;
    use polar_anime::anime_lists::{AnimeMapping, SeasonNumbers};

    fn show(seasons: &[u32]) -> Meta {
        let videos: Vec<_> = (1..).zip(seasons).flat_map(|(season, count)| {
            (1..=*count).map(move |episode| serde_json::json!({ "id": format!("tt1:{season}:{episode}"), "title": "", "season": season, "episode": episode }))
        }).collect();
        serde_json::from_value(serde_json::json!({ "id": "tt1", "type": "series", "name": "A show", "videos": videos }))
            .unwrap()
    }

    fn anime(mal: u32, season: u32, offset: u32) -> AnimeMapping {
        let numbers = |number| Some(SeasonNumbers { tvdb: Some(number), tmdb: None });
        AnimeMapping {
            ty: Some("TV".into()),
            mal_id: Some(mal),
            season: numbers(season),
            episode_offset: numbers(offset),
            ..Default::default()
        }
    }

    fn split(meta: &Meta, known: &[AnimeMapping]) -> Vec<Part> {
        parts(meta, known, "2026-12-23".parse().unwrap())
    }

    fn ids(extras: &Extras) -> Vec<(&str, Extra)> {
        let mut ids: Vec<_> = extras.iter().map(|(id, extra)| (id.as_str(), *extra)).collect();
        ids.sort_by_key(|(id, _)| *id);
        ids
    }

    #[test]
    fn a_long_show_is_counted_through() {
        let parts = split(&show(&[3, 3]), &[anime(20, 1, 0)]);
        assert_eq!(parts.len(), 1);
        let flags = EpisodeFlags { filler: vec![5], recap: vec![3], source: Some(Source::Jikan) };
        assert_eq!(ids(&extras(&parts[0].episodes, &flags)), [("tt1:1:3", Extra::Recap), ("tt1:2:2", Extra::Filler)]);
    }

    #[test]
    fn each_anime_of_a_show_has_its_own_numbers() {
        let parts = split(&show(&[2, 4]), &[anime(1, 1, 0), anime(2, 2, 0), anime(3, 2, 2)]);
        assert_eq!(
            parts.iter().map(|part| (part.anime.mal, part.episodes.len())).collect::<Vec<_>>(),
            [(Some(1), 2), (Some(2), 2), (Some(3), 2)]
        );
        let own = EpisodeFlags { filler: vec![2], recap: Vec::new(), source: Some(Source::Jikan) };
        assert_eq!(ids(&extras(&parts[2].episodes, &own)), [("tt1:2:4", Extra::Filler)]);
        let whole = EpisodeFlags { filler: vec![5], recap: Vec::new(), source: Some(Source::AnimeFillerList) };
        assert_eq!(ids(&extras(&parts[2].episodes, &whole)), [("tt1:2:3", Extra::Filler)]);
    }

    #[test]
    fn the_story_goes_on_after_what_it_can_do_without() {
        let meta = show(&[3, 2]);
        let extras = Extras::from([("tt1:1:3".into(), Extra::Filler), ("tt1:2:1".into(), Extra::Recap)]);
        assert_eq!(next_of_story(&meta, "tt1:1:2", &extras).unwrap().id, "tt1:2:2");
        assert_eq!(next_of_story(&meta, "tt1:1:1", &extras).unwrap().id, "tt1:1:2");
        assert!(next_of_story(&meta, "tt1:2:2", &extras).is_none());
    }
}
