//! Anime hub, identity lookup, fallback metadata, filler flags, and AniSkip fallback shared
//! across [`crate::AppCore`] and the Tauri shell.

use std::collections::{HashMap, HashSet};

use futures::stream::{self, StreamExt};
use polar_addon::{Meta, MetaDetails, MetaPreview, Video};
use polar_anime::{
    filler_slug, AnimeBrowsePage, AnimeBrowseQuery, AnimeCatalog, AnimeHome, AnimeItem, AnimeKey, AnimeLists,
    AnimeRichDetails, AnimeShowInfo, AnimeTitle, EpisodeFlags, JikanEpisode,
};
use polar_index::{Indexer, SmartSearch};

use crate::core::{AppCore, AppError};
use crate::locks::Locked;

pub async fn hydrate_anime_items(indexer: &Indexer, items: Vec<AnimeItem>) -> Vec<AnimeItem> {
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

pub async fn previews_to_anime_items(previews: Vec<MetaPreview>, lists: &AnimeLists) -> Vec<AnimeItem> {
    let mappings: Vec<Option<polar_anime::AnimeMapping>> = lists
        .with_lookup(|idx| {
            previews
                .iter()
                .map(|p| if p.id.starts_with("tt") { idx.as_ref().and_then(|i| i.find_imdb(&p.id)) } else { None })
                .collect()
        })
        .await;
    let mut out = Vec::with_capacity(previews.len());
    for (p, mapped) in previews.into_iter().zip(mappings) {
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

pub async fn resolve_evergreen_shelf(
    indexer: &Indexer,
    lists: &AnimeLists,
    catalog: &AnimeCatalog,
    use_tmdb: bool,
    shelf: &str,
    genre: Option<&str>,
    page: u32,
) -> Result<AnimeBrowsePage, AppError> {
    if use_tmdb {
        if let Ok((previews, has_next_page)) = indexer.anime_discover(shelf, genre, page).await {
            let items = previews_to_anime_items(previews, lists).await;
            return Ok(AnimeBrowsePage { items, has_next_page });
        }
    }
    let page = catalog.catalog_shelf(shelf, genre, page, lists).await.map_err(AppError::Network)?;
    let items = hydrate_anime_items(indexer, page.items).await;
    Ok(AnimeBrowsePage { items, has_next_page: page.has_next_page })
}

pub async fn anime_home(
    indexer: &Indexer,
    lists: &AnimeLists,
    catalog: &AnimeCatalog,
    include_evergreen: bool,
    tmdb_anime_catalogs: bool,
) -> Result<AnimeHome, AppError> {
    let use_tmdb = include_evergreen && indexer.has_tmdb() && tmdb_anime_catalogs;
    if !use_tmdb {
        let home = catalog.home(lists, include_evergreen).await.map_err(|e| {
            tracing::warn!("anime_home batch failed: {e}");
            AppError::Network(e)
        })?;
        if indexer.has_tmdb() {
            let (season, upcoming, trending, top, popular, movies) = tokio::join!(
                hydrate_anime_items(indexer, home.season),
                hydrate_anime_items(indexer, home.upcoming),
                hydrate_anime_items(indexer, home.trending),
                hydrate_anime_items(indexer, home.top),
                hydrate_anime_items(indexer, home.popular),
                hydrate_anime_items(indexer, home.movies),
            );
            return Ok(AnimeHome { season, trending, upcoming, top, popular, movies });
        }
        return Ok(home);
    }

    let (seasonal, trending, top, popular, movies) = tokio::join!(
        async {
            match catalog.home(lists, false).await {
                Ok(h) => {
                    tokio::join!(hydrate_anime_items(indexer, h.season), hydrate_anime_items(indexer, h.upcoming),)
                }
                Err(e) => {
                    tracing::warn!("anime_home seasonal failed: {e}");
                    (Vec::new(), Vec::new())
                }
            }
        },
        resolve_evergreen_shelf(indexer, lists, catalog, true, "trending", None, 1),
        resolve_evergreen_shelf(indexer, lists, catalog, true, "top", None, 1),
        resolve_evergreen_shelf(indexer, lists, catalog, true, "popular", None, 1),
        resolve_evergreen_shelf(indexer, lists, catalog, true, "movies", None, 1),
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

pub async fn anime_schedule(
    indexer: &Indexer,
    lists: &AnimeLists,
    catalog: &AnimeCatalog,
    day: Option<&str>,
) -> Result<Vec<AnimeItem>, AppError> {
    let raw = catalog.schedule(day, lists).await.map_err(AppError::Network)?;
    Ok(hydrate_anime_items(indexer, raw).await)
}

pub async fn anime_browse(
    indexer: &Indexer,
    lists: &AnimeLists,
    catalog: &AnimeCatalog,
    query: &AnimeBrowseQuery,
    smart: Option<&SmartSearch>,
) -> Result<AnimeBrowsePage, AppError> {
    let search_q = Some(query.search.trim()).filter(|s| !s.is_empty());
    if let (Some(q), true, Some(smart)) = (search_q, query.page <= 1, smart) {
        let direct = smart.search_detailed(q, 24).await;
        let is_title_intent = matches!(
            direct.intent,
            polar_index::SmartIntent::ExactTitle { .. } | polar_index::SmartIntent::FuzzyTitle { .. }
        );
        let smart_future = async {
            if is_title_intent || direct.hits.iter().any(|h| h.media_type == "anime") {
                direct.hits
            } else {
                smart.search(&format!("{q} anime"), 24).await
            }
        };
        let (live_res, smart_hits) = tokio::join!(catalog.browse(query, lists), smart_future);
        let smart_previews: Vec<MetaPreview> =
            smart_hits.into_iter().filter(|h| h.media_type == "anime").map(|h| h.to_meta_preview()).collect();

        let (live_items, has_next_page) = match live_res {
            Ok(page) => (hydrate_anime_items(indexer, page.items).await, page.has_next_page),
            Err(e) => {
                if smart_previews.is_empty() {
                    return Err(AppError::Network(e));
                }
                tracing::warn!("anime_browse upstream failed, using smart search fallback: {e}");
                (Vec::new(), false)
            }
        };

        if !smart_previews.is_empty() {
            let live_as_previews: Vec<MetaPreview> = live_items.iter().map(anime_item_to_preview).collect();
            let smart_first = polar_index::should_lead_with_smart(q, &[], &live_as_previews);
            if smart_first || live_items.len() < 4 {
                let smart_anime =
                    hydrate_anime_items(indexer, previews_to_anime_items(smart_previews, lists).await).await;
                let merged = merge_anime_lists(smart_anime, live_items, smart_first);
                return Ok(AnimeBrowsePage { items: merged, has_next_page });
            }
        }
        return Ok(AnimeBrowsePage { items: live_items, has_next_page });
    }

    let page = catalog.browse(query, lists).await.map_err(AppError::Network)?;
    let items = hydrate_anime_items(indexer, page.items).await;
    Ok(AnimeBrowsePage { items, has_next_page: page.has_next_page })
}

fn anime_item_to_preview(a: &AnimeItem) -> MetaPreview {
    MetaPreview {
        id: a.id.clone(),
        ty: a.ty.clone(),
        name: a.name.clone(),
        poster: a.poster.clone(),
        background: a.background.clone(),
        logo: a.logo.clone(),
        logos: a.logos.clone(),
        description: a.description.clone(),
        release_info: a.year.map(|y| y.to_string()),
        imdb_rating: a.score.map(|s| format!("{s:.1}")),
        genres: a.genres.clone(),
        certification: a.certification.clone(),
    }
}

fn merge_anime_lists(smart: Vec<AnimeItem>, live: Vec<AnimeItem>, smart_first: bool) -> Vec<AnimeItem> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(live.len() + smart.len());
    if smart_first {
        let live_by_id: HashMap<String, AnimeItem> = live.iter().cloned().map(|i| (i.id.clone(), i)).collect();
        for s in smart {
            if seen.insert(s.id.clone()) {
                out.push(live_by_id.get(&s.id).cloned().unwrap_or(s));
            }
        }
        out.extend(live.into_iter().filter(|l| seen.insert(l.id.clone())));
    } else {
        out.extend(live.into_iter().filter(|l| seen.insert(l.id.clone())));
        out.extend(smart.into_iter().filter(|s| seen.insert(s.id.clone())));
    }
    out
}

pub async fn anime_show_info(lists: &AnimeLists, id: &str, unmapped_is_anime: bool) -> AnimeShowInfo {
    if id.starts_with("tt") {
        let seasons = lists.find_all_for_imdb(id).await;
        let Some(f) = seasons.first() else { return AnimeShowInfo::default() };
        let (mal_id, anilist_id, kitsu_id) = (f.mal_id, f.anilist_id, f.kitsu_id);
        return AnimeShowInfo { is_anime: true, mal_id, anilist_id, kitsu_id, imdb_id: Some(id.to_owned()), seasons };
    }
    let Some(key) = parse_prefixed_anime_key(id) else { return AnimeShowInfo::default() };
    let mut base = match key {
        AnimeKey::Kitsu(v) => AnimeShowInfo { is_anime: true, kitsu_id: Some(v), ..Default::default() },
        AnimeKey::Mal(v) => AnimeShowInfo { is_anime: true, mal_id: Some(v), ..Default::default() },
        AnimeKey::Anilist(v) => AnimeShowInfo { is_anime: true, anilist_id: Some(v), ..Default::default() },
        AnimeKey::Imdb(_) => return AnimeShowInfo::default(),
    };
    let Some(m) = lists.find(&key).await else {
        return if unmapped_is_anime { base } else { AnimeShowInfo::default() };
    };
    let all = match &m.imdb_id {
        Some(imdb) => lists.find_all_for_imdb(imdb).await,
        None => Vec::new(),
    };
    base.mal_id = base.mal_id.or(m.mal_id);
    base.anilist_id = base.anilist_id.or(m.anilist_id);
    base.kitsu_id = base.kitsu_id.or(m.kitsu_id);
    base.imdb_id = m.imdb_id.clone();
    base.seasons = if all.is_empty() { vec![m] } else { all };
    base
}

pub fn parse_prefixed_anime_key(id: &str) -> Option<AnimeKey> {
    let (prefix, rest) = id.split_once(':')?;
    let v = rest.parse::<u32>().ok()?;
    match prefix {
        "kitsu" => Some(AnimeKey::Kitsu(v)),
        "mal" => Some(AnimeKey::Mal(v)),
        "anilist" => Some(AnimeKey::Anilist(v)),
        _ => None,
    }
}

/// Resolves `mal:`, `anilist:`, or `kitsu:` metadata via IMDb mapping or AniList/Jikan fallback.
/// Returns `None` if `id` is not a handled anime id (or a kitsu id without mapping).
pub async fn resolve_anime_meta(
    indexer: &Indexer,
    lists: &AnimeLists,
    catalog: &AnimeCatalog,
    ty: &str,
    id: &str,
) -> Option<Result<Meta, AppError>> {
    let key = parse_prefixed_anime_key(id)?;
    let mapped = lists.find(&key).await;
    if let Some(imdb) = mapped.as_ref().and_then(|m| m.imdb_id.as_deref()).filter(|s| s.starts_with("tt")) {
        if let Ok(meta) = indexer.meta(ty, imdb).await {
            return Some(Ok(meta));
        }
    }
    let (res, kitsu, fallback) = match key {
        AnimeKey::Mal(mal_id) => (catalog.mal_entry(mal_id, lists).await, None, format!("mal:{mal_id}")),
        AnimeKey::Anilist(al_id) => (catalog.anilist_entry(al_id, lists).await, None, format!("anilist:{al_id}")),
        AnimeKey::Kitsu(kitsu_id) => {
            let mal_id = mapped.and_then(|m| m.mal_id)?;
            (catalog.mal_entry(mal_id, lists).await, Some(kitsu_id), format!("mal:{mal_id}"))
        }
        AnimeKey::Imdb(_) => return None,
    };
    Some(res.map(|(item, eps)| anime_item_to_fallback_meta(item, eps, kitsu, fallback)).map_err(AppError::Network))
}

fn anime_item_to_fallback_meta(
    item: AnimeItem,
    eps: Vec<JikanEpisode>,
    kitsu: Option<u32>,
    fallback_prefix: String,
) -> Meta {
    let prefix = kitsu.or(item.kitsu_id).map(|k| format!("kitsu:{k}")).unwrap_or(fallback_prefix);
    let thumb = item.background.clone().or_else(|| item.poster.clone());
    let mk_video = |episode: u32, title: String, released: Option<String>| Video {
        id: format!("{prefix}:{episode}"),
        title,
        season: 1,
        episode,
        released,
        thumbnail: thumb.clone(),
        overview: None,
        rating: None,
    };
    let videos: Vec<Video> = if item.ty == "movie" {
        Vec::new()
    } else if !eps.is_empty() {
        eps.into_iter().map(|e| mk_video(e.number, e.title, e.aired)).collect()
    } else {
        (1..=item.episodes.unwrap_or(0)).map(|n| mk_video(n, format!("Episode {n}"), None)).collect()
    };
    Meta {
        preview: anime_item_to_preview(&item),
        runtime: item.duration.map(|d| format!("{d} min")),
        cast: Vec::new(),
        director: Vec::new(),
        trailer_yt_id: None,
        trailer_source: None,
        videos,
        people: Vec::new(),
        details: MetaDetails::default(),
        crew: Vec::new(),
        extras: Vec::new(),
    }
}

pub(crate) fn mapping_episode_offset(mapping: &polar_anime::AnimeMapping, season: u32) -> u32 {
    let prefer_tvdb = mapping.season.and_then(|s| s.tvdb) == Some(season);
    mapping.episode_offset.and_then(|o| if prefer_tvdb { o.tvdb.or(o.tmdb) } else { o.tmdb.or(o.tvdb) }).unwrap_or(0)
}

impl AppCore {
    pub async fn anime_home(&self, include_evergreen: bool) -> Result<AnimeHome, AppError> {
        let tmdb_catalogs = self.store.locked().data.settings.tmdb_anime_catalogs;
        anime_home(&self.indexer(), &self.anime_lists, &self.anime_catalog, include_evergreen, tmdb_catalogs).await
    }

    pub async fn anime_schedule(&self, day: Option<&str>) -> Result<Vec<AnimeItem>, AppError> {
        anime_schedule(&self.indexer(), &self.anime_lists, &self.anime_catalog, day).await
    }

    pub async fn anime_browse(&self, query: &AnimeBrowseQuery) -> Result<AnimeBrowsePage, AppError> {
        anime_browse(&self.indexer(), &self.anime_lists, &self.anime_catalog, query, None).await
    }

    pub async fn anime_show_info(&self, id: &str) -> AnimeShowInfo {
        anime_show_info(&self.anime_lists, id, false).await
    }

    pub async fn anime_details(
        &self,
        anilist_id: Option<u32>,
        mal_id: Option<u32>,
    ) -> Result<AnimeRichDetails, AppError> {
        self.anime_catalog.details(anilist_id, mal_id).await.map_err(AppError::Network)
    }

    pub async fn anime_episode_flags(&self, mal_id: u32, titles: &[String]) -> EpisodeFlags {
        let mut seen = HashSet::new();
        let slugs: Vec<String> =
            titles.iter().map(|t| filler_slug(t)).filter(|s| !s.is_empty() && seen.insert(s.clone())).collect();
        self.fillers.get(mal_id, &slugs).await
    }

    pub(crate) async fn resolve_mal_episode(&self, video_id: &str) -> Option<(u32, u32)> {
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
        if let Some(rest) = video_id.strip_prefix("anilist:") {
            let (id_s, ep_s) = rest.split_once(':')?;
            let anilist: u32 = id_s.parse().ok()?;
            let ep: u32 = ep_s.parse().ok()?;
            let mal = self.anime_lists.find(&AnimeKey::Anilist(anilist)).await?.mal_id?;
            return Some((mal, ep));
        }
        if video_id.starts_with("tt") {
            let mut parts = video_id.split(':');
            let imdb = parts.next()?;
            let season: u32 = parts.next()?.parse().ok()?;
            let ep: u32 = parts.next()?.parse().ok()?;
            let mapping = self.anime_lists.find_for_episode(imdb, season, ep).await?;
            let mal = mapping.mal_id?;
            let offset = mapping_episode_offset(&mapping, season);
            let mal_ep = if ep > offset { ep - offset } else { ep };
            return Some((mal, mal_ep));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::platform::{ArcSecretStore, NoopEventSink, PlatformPaths};

    use super::*;

    #[tokio::test]
    async fn resolve_mal_episode_handles_anilist_prefix_and_split_cour_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(
            cache.join("anime-list-mini.json"),
            r#"[
                {"type":"TV","anilist_id":2001,"mal_id":201,"kitsu_id":501,"imdb_id":["tt0000901"],"season":{"tvdb":3,"tmdb":3},"episode_offset":{"tvdb":0}},
                {"type":"TV","anilist_id":2002,"mal_id":202,"kitsu_id":502,"imdb_id":["tt0000901"],"season":{"tvdb":3,"tmdb":3},"episode_offset":{"tvdb":12}}
            ]"#,
        )
        .unwrap();
        let core = AppCore::open(
            PlatformPaths::under(dir.path().to_path_buf()),
            ArcSecretStore::unavailable(),
            Arc::new(NoopEventSink),
        )
        .unwrap();

        assert_eq!(core.resolve_mal_episode("mal:201:4").await, Some((201, 4)));
        assert_eq!(core.resolve_mal_episode("kitsu:501:6").await, Some((201, 6)));
        assert_eq!(core.resolve_mal_episode("anilist:2002:5").await, Some((202, 5)));
        assert_eq!(core.resolve_mal_episode("tt0000901:3:5").await, Some((201, 5)));
        assert_eq!(core.resolve_mal_episode("tt0000901:3:17").await, Some((202, 5)));
    }
}
