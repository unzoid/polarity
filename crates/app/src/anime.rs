//! Anime hub, identity lookup, filler flags, and AniSkip fallback wired into [`crate::AppCore`].

use std::collections::HashSet;

use futures::stream::{self, StreamExt};
use polar_addon::MetaPreview;
use polar_anime::{
    filler_slug, AnimeBrowsePage, AnimeBrowseQuery, AnimeHome, AnimeItem, AnimeKey, AnimeLists, AnimeRichDetails,
    AnimeShowInfo, AnimeTitle, EpisodeFlags,
};
use polar_index::Indexer;

use crate::core::{AppCore, AppError};
use crate::introdb::{Segments, Span};
use crate::locks::Locked;

async fn hydrate_anime_items(indexer: &Indexer, items: Vec<AnimeItem>) -> Vec<AnimeItem> {
    if !indexer.has_tmdb() {
        return items;
    }
    let hydrated: Vec<AnimeItem> = stream::iter(items)
        .map(|mut item| async move {
            let imdb = item.id.starts_with("tt").then_some(item.id.as_str());
            if let Some(art) = indexer.anime_art(&item.ty, item.tmdb_id.map(u64::from), imdb).await {
                if let Some(tt) = art.imdb_id.filter(|s| s.starts_with("tt")) {
                    item.id = tt;
                }
                item.tmdb_id = Some(art.tmdb_id as u32);
                if let Some(bg) = art.background {
                    item.background = Some(bg);
                }
                if let Some(poster) = art.poster {
                    if item.poster_fallback.is_none() {
                        item.poster_fallback = item.poster.clone();
                    }
                    item.poster = Some(poster);
                }
                if !art.logos.is_empty() {
                    item.logo = art.logo.or_else(|| art.logos.first().cloned());
                    item.logos = art.logos;
                }
                if art.certification.is_some() {
                    item.certification = art.certification;
                }
            }
            item
        })
        .buffered(12)
        .collect()
        .await;

    let mut seen = HashSet::new();
    hydrated.into_iter().filter(|i| seen.insert(i.id.clone())).collect()
}

async fn previews_to_anime_items(previews: Vec<MetaPreview>, lists: &AnimeLists) -> Vec<AnimeItem> {
    let mut out = Vec::with_capacity(previews.len());
    for p in previews {
        let mapped = if p.id.starts_with("tt") { lists.find(&AnimeKey::Imdb(p.id.clone())).await } else { None };
        let year = p.release_info.as_deref().and_then(|s| s.get(..4)).and_then(|y| y.parse::<u16>().ok());
        let score = p.imdb_rating.as_deref().and_then(|s| s.parse::<f32>().ok());
        let format = Some(if p.ty == "movie" { "MOVIE" } else { "TV" }.to_owned());
        let logo = p.logo.or_else(|| {
            p.id.starts_with("tt").then(|| format!("https://images.metahub.space/logo/medium/{}/img", p.id))
        });
        let logos = if !p.logos.is_empty() { p.logos } else { logo.clone().into_iter().collect() };
        out.push(AnimeItem {
            id: p.id,
            ty: p.ty,
            titles: AnimeTitle { english: Some(p.name.clone()), romaji: None, native: None },
            name: p.name,
            poster: p.poster,
            poster_fallback: None,
            background: p.background,
            logo,
            logos,
            description: p.description,
            year,
            score,
            genres: p.genres,
            format,
            status: None,
            episodes: None,
            duration: None,
            certification: p.certification,
            season_hint: None,
            season_label: None,
            airing: None,
            mal_id: mapped.as_ref().and_then(|m| m.mal_id),
            anilist_id: mapped.as_ref().and_then(|m| m.anilist_id),
            kitsu_id: mapped.as_ref().and_then(|m| m.kitsu_id),
            tmdb_id: mapped.as_ref().and_then(|m| m.themoviedb_id),
            start_date: None,
            mature: false,
        });
    }
    out
}

impl AppCore {
    async fn resolve_evergreen_shelf(
        &self,
        indexer: &Indexer,
        use_tmdb: bool,
        shelf: &str,
        genre: Option<&str>,
        page: u32,
    ) -> Result<AnimeBrowsePage, AppError> {
        if use_tmdb {
            if let Ok((previews, has_next_page)) = indexer.anime_discover(shelf, genre, page).await {
                let items = previews_to_anime_items(previews, &self.anime_lists).await;
                return Ok(AnimeBrowsePage { items, has_next_page });
            }
        }
        let page =
            self.anime_catalog.catalog_shelf(shelf, genre, page, &self.anime_lists).await.map_err(AppError::Network)?;
        let items = hydrate_anime_items(indexer, page.items).await;
        Ok(AnimeBrowsePage { items, has_next_page: page.has_next_page })
    }

    /// Fetches the Anime Home shelves (This Season, Trending, Upcoming, Top, Popular, Movies).
    /// When a TMDB key is configured, respects `tmdb_anime_catalogs` for evergreen TMDB Discover
    /// shelves and hydrates AniList items with localized TMDB posters, 16:9 fanart, and logos.
    pub async fn anime_home(&self, include_evergreen: bool) -> Result<AnimeHome, AppError> {
        let indexer = self.indexer();
        let tmdb_catalogs = self.store.locked().data.settings.tmdb_anime_catalogs;
        let use_tmdb = include_evergreen && indexer.has_tmdb() && tmdb_catalogs;

        if !use_tmdb {
            let home =
                self.anime_catalog.home(&self.anime_lists, include_evergreen).await.map_err(AppError::Network)?;
            if indexer.has_tmdb() {
                let (season, upcoming, trending, top, popular, movies) = tokio::join!(
                    hydrate_anime_items(&indexer, home.season),
                    hydrate_anime_items(&indexer, home.upcoming),
                    hydrate_anime_items(&indexer, home.trending),
                    hydrate_anime_items(&indexer, home.top),
                    hydrate_anime_items(&indexer, home.popular),
                    hydrate_anime_items(&indexer, home.movies),
                );
                return Ok(AnimeHome { season, trending, upcoming, top, popular, movies });
            }
            return Ok(home);
        }

        let (seasonal, trending, top, popular, movies) = tokio::join!(
            async {
                match self.anime_catalog.home(&self.anime_lists, false).await {
                    Ok(h) => {
                        let (season, upcoming) = tokio::join!(
                            hydrate_anime_items(&indexer, h.season),
                            hydrate_anime_items(&indexer, h.upcoming),
                        );
                        (season, upcoming)
                    }
                    Err(e) => {
                        tracing::warn!("anime_home seasonal failed: {e}");
                        (Vec::new(), Vec::new())
                    }
                }
            },
            self.resolve_evergreen_shelf(&indexer, true, "trending", None, 1),
            self.resolve_evergreen_shelf(&indexer, true, "top", None, 1),
            self.resolve_evergreen_shelf(&indexer, true, "popular", None, 1),
            self.resolve_evergreen_shelf(&indexer, true, "movies", None, 1),
        );

        let (season, upcoming) = seasonal;
        let trending = trending.map(|p| p.items).unwrap_or_default();
        let top = top.map(|p| p.items).unwrap_or_default();
        let popular = popular.map(|p| p.items).unwrap_or_default();
        let movies = movies.map(|p| p.items).unwrap_or_default();

        if season.is_empty() && trending.is_empty() && top.is_empty() && popular.is_empty() {
            return Err(AppError::Network("Could not load anime catalogs".into()));
        }

        Ok(AnimeHome { season, trending, upcoming, top, popular, movies })
    }

    /// Fetches the weekly anime airing schedule (`day`: optional `"monday"`..`"sunday"`).
    pub async fn anime_schedule(&self, day: Option<&str>) -> Result<Vec<AnimeItem>, AppError> {
        let indexer = self.indexer();
        let raw = self.anime_catalog.schedule(day, &self.anime_lists).await.map_err(AppError::Network)?;
        Ok(hydrate_anime_items(&indexer, raw).await)
    }

    /// Searches and filters the AniList anime catalog with pagination.
    pub async fn anime_browse(&self, query: &AnimeBrowseQuery) -> Result<AnimeBrowsePage, AppError> {
        let indexer = self.indexer();
        let page = self.anime_catalog.browse(query, &self.anime_lists).await.map_err(AppError::Network)?;
        let items = hydrate_anime_items(&indexer, page.items).await;
        Ok(AnimeBrowsePage { items, has_next_page: page.has_next_page })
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
