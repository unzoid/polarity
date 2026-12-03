//! Anime hub, identity lookup, filler flags, and AniSkip fallback wired into [`crate::AppCore`].

use std::collections::HashSet;

use polar_anime::{
    filler_slug, AnimeBrowsePage, AnimeBrowseQuery, AnimeHome, AnimeItem, AnimeKey, AnimeRichDetails, AnimeShowInfo,
    EpisodeFlags,
};

use crate::core::{AppCore, AppError};
use crate::introdb::{Segments, Span};

impl AppCore {
    /// Fetches the batched AniList Anime Home shelves (This Season, Trending, Upcoming, Top, Popular, Movies).
    pub async fn anime_home(&self, include_evergreen: bool) -> Result<AnimeHome, AppError> {
        self.anime_catalog.home(&self.anime_lists, include_evergreen).await.map_err(AppError::Network)
    }

    /// Fetches the weekly anime airing schedule (`day`: optional `"monday"`..`"sunday"`).
    pub async fn anime_schedule(&self, day: Option<&str>) -> Result<Vec<AnimeItem>, AppError> {
        self.anime_catalog.schedule(day, &self.anime_lists).await.map_err(AppError::Network)
    }

    /// Searches and filters the AniList anime catalog with pagination.
    pub async fn anime_browse(&self, query: &AnimeBrowseQuery) -> Result<AnimeBrowsePage, AppError> {
        self.anime_catalog.browse(query, &self.anime_lists).await.map_err(AppError::Network)
    }

    /// Fast local Fribb `anime-lists` lookup identifying whether an IMDb/Kitsu/MAL/AniList ID is
    /// an anime and listing all franchise seasons.
    pub async fn anime_show_info(&self, id: &str) -> AnimeShowInfo {
        if id.starts_with("tt") {
            let seasons = self.anime_lists.find_all_for_imdb(id).await;
            if seasons.is_empty() {
                return AnimeShowInfo::default();
            }
            let first = &seasons[0];
            return AnimeShowInfo {
                is_anime: true,
                mal_id: first.mal_id,
                anilist_id: first.anilist_id,
                kitsu_id: first.kitsu_id,
                imdb_id: Some(id.to_owned()),
                seasons,
            };
        }

        let key = if let Some(v) = id.strip_prefix("kitsu:").and_then(|s| s.parse::<u32>().ok()) {
            Some(AnimeKey::Kitsu(v))
        } else if let Some(v) = id.strip_prefix("mal:").and_then(|s| s.parse::<u32>().ok()) {
            Some(AnimeKey::Mal(v))
        } else {
            id.strip_prefix("anilist:").and_then(|s| s.parse::<u32>().ok()).map(AnimeKey::Anilist)
        };

        let Some(key) = key else { return AnimeShowInfo::default() };
        let Some(m) = self.anime_lists.find(&key).await else { return AnimeShowInfo::default() };
        let seasons = match &m.imdb_id {
            Some(imdb) => {
                let all = self.anime_lists.find_all_for_imdb(imdb).await;
                if all.is_empty() {
                    vec![m.clone()]
                } else {
                    all
                }
            }
            None => vec![m.clone()],
        };
        AnimeShowInfo {
            is_anime: true,
            mal_id: m.mal_id,
            anilist_id: m.anilist_id,
            kitsu_id: m.kitsu_id,
            imdb_id: m.imdb_id,
            seasons,
        }
    }

    /// Fetches lazy-loaded AniList rich details (studios, rankings, tags, characters, voice actors).
    pub async fn anime_details(
        &self,
        anilist_id: Option<u32>,
        mal_id: Option<u32>,
    ) -> Result<AnimeRichDetails, AppError> {
        self.anime_catalog.details(anilist_id, mal_id).await.map_err(AppError::Network)
    }

    /// Fetches filler and recap episode numbers for a MAL entry (cached 24h on disk).
    pub async fn anime_episode_flags(&self, mal_id: u32, titles: &[String]) -> EpisodeFlags {
        let mut seen = HashSet::new();
        let slugs: Vec<String> =
            titles.iter().map(|t| filler_slug(t)).filter(|s| !s.is_empty() && seen.insert(s.clone())).collect();
        self.fillers.get(mal_id, &slugs).await
    }

    /// Resolves `(mal_id, episode)` for an anime `video_id` (`tt…:s:e`, `kitsu:N:e`, `mal:N:e`) and
    /// merges any missing OP/ED/recap timestamps from AniSkip into `base`.
    pub(crate) async fn merge_aniskip_segments(&self, video_id: &str, mut base: Segments) -> Segments {
        if base.intro.is_some() && base.outro.is_some() && base.recap.is_some() {
            return base;
        }
        let target = self.resolve_mal_episode(video_id).await;
        let Some((mal_id, episode)) = target else { return base };
        let ani = self.aniskip.segments(mal_id, episode).await;
        if base.intro.is_none() {
            base.intro = ani.intro.map(|s| Span { start: s.start, end: s.end });
        }
        if base.recap.is_none() {
            base.recap = ani.recap.map(|s| Span { start: s.start, end: s.end });
        }
        if base.outro.is_none() {
            base.outro = ani.outro.map(|s| Span { start: s.start, end: s.end });
        }
        base
    }

    async fn resolve_mal_episode(&self, video_id: &str) -> Option<(u32, u32)> {
        if let Some(rest) = video_id.strip_prefix("mal:") {
            let (id_s, ep_s) = rest.split_once(':')?;
            return Some((id_s.parse().ok()?, ep_s.parse().ok()?));
        }
        if let Some(rest) = video_id.strip_prefix("kitsu:") {
            let (id_s, ep_s) = rest.split_once(':')?;
            let kitsu: u32 = id_s.parse().ok()?;
            let ep: u32 = ep_s.parse().ok()?;
            let mal = self.anime_lists.find(&AnimeKey::Kitsu(kitsu)).await?.mal_id?;
            return Some((mal, ep));
        }
        if video_id.starts_with("tt") {
            let mut parts = video_id.split(':');
            let imdb = parts.next()?;
            let season: u32 = parts.next()?.parse().ok()?;
            let ep: u32 = parts.next()?.parse().ok()?;
            let mal = self.anime_lists.find_for_season(imdb, season).await?.mal_id?;
            return Some((mal, ep));
        }
        None
    }
}
