//! Fribb/anime-lists (https://github.com/Fribb/anime-lists): one JSON file
//! mapping each anime's AniList, MyAnimeList, Kitsu and AniDB ids to its
//! IMDb, TMDB and TVDB ids. Downloaded at runtime, cached locally, refreshed weekly.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::write_atomic;

/// How long the file is used before downloading it again.
pub const TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// After a failed download, how long to keep the old file before trying again.
const RETRY: Duration = Duration::from_secs(60 * 60);
const FILE: &str = "anime-list-mini.json";
const URL: &str = "https://raw.githubusercontent.com/Fribb/anime-lists/master/anime-list-mini.json";

/// What to look a show up by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnimeKey {
    Anilist(u32),
    Mal(u32),
    Kitsu(u32),
    /// `tt…`. Several entries (a show's seasons) can share one; the TV entry for its first season is chosen.
    Imdb(String),
}

/// One anime's ids, named as ani.zip names them in its `mappings`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AnimeMapping {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub ty: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anilist_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mal_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kitsu_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anidb_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imdb_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub themoviedb_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thetvdb_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<SeasonNumbers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode_offset: Option<SeasonNumbers>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SeasonNumbers {
    #[serde(default, deserialize_with = "first", skip_serializing_if = "Option::is_none")]
    pub tvdb: Option<u32>,
    #[serde(default, deserialize_with = "first", skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<u32>,
}

#[derive(Deserialize)]
struct Raw {
    #[serde(rename = "type")]
    ty: Option<String>,
    #[serde(default, deserialize_with = "first")]
    anilist_id: Option<u32>,
    #[serde(default, deserialize_with = "first")]
    mal_id: Option<u32>,
    #[serde(default, deserialize_with = "first")]
    kitsu_id: Option<u32>,
    #[serde(default, deserialize_with = "first")]
    anidb_id: Option<u32>,
    #[serde(default, deserialize_with = "all")]
    imdb_id: Option<Vec<String>>,
    themoviedb_id: Option<RawTmdb>,
    #[serde(default, deserialize_with = "first")]
    tvdb_id: Option<u32>,
    season: Option<SeasonNumbers>,
    episode_offset: Option<SeasonNumbers>,
}

#[derive(Deserialize)]
struct RawTmdb {
    #[serde(default, deserialize_with = "first")]
    tv: Option<u32>,
    #[serde(default, deserialize_with = "first")]
    movie: Option<u32>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

fn first<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    Ok(all(d)?.and_then(|v| v.into_iter().next()))
}

fn all<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Vec<T>>, D::Error> {
    Ok(Option::<OneOrMany<T>>::deserialize(d)?.map(|v| match v {
        OneOrMany::One(x) => vec![x],
        OneOrMany::Many(xs) => xs,
    }))
}

impl From<Raw> for AnimeMapping {
    fn from(r: Raw) -> Self {
        Self {
            ty: r.ty,
            anilist_id: r.anilist_id,
            mal_id: r.mal_id,
            kitsu_id: r.kitsu_id,
            anidb_id: r.anidb_id,
            imdb_id: r.imdb_id.and_then(|v| v.into_iter().find(|id| id.starts_with("tt"))),
            themoviedb_id: r.themoviedb_id.and_then(|t| t.tv.or(t.movie)),
            thetvdb_id: r.tvdb_id,
            season: r.season,
            episode_offset: r.episode_offset,
        }
    }
}

#[derive(Default)]
struct Index {
    entries: Vec<AnimeMapping>,
    anilist: HashMap<u32, usize>,
    mal: HashMap<u32, usize>,
    kitsu: HashMap<u32, usize>,
    imdb: HashMap<String, usize>,
    imdb_all: HashMap<String, Vec<usize>>,
    tmdb_tv_all: HashMap<u32, Vec<usize>>,
    tmdb_movie_all: HashMap<u32, Vec<usize>>,
    skipped: usize,
}

/// Splits a JSON array byte slice into zero-copy slices per top-level element, or `None` if not a valid array wrapper.
fn json_array_elements(bytes: &[u8]) -> Option<Vec<&[u8]>> {
    let trimmed = bytes.trim_ascii();
    let inner = trimmed.strip_prefix(b"[")?.strip_suffix(b"]")?.trim_ascii();
    if inner.is_empty() {
        return Some(Vec::new());
    }
    let (mut out, mut depth, mut in_str, mut escape, mut start) =
        (Vec::with_capacity(inner.len() / 160 + 1), 0usize, false, false, 0usize);
    for (i, &b) in inner.iter().enumerate() {
        if in_str {
            match b {
                _ if escape => escape = false,
                b'\\' => escape = true,
                b'"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.checked_sub(1)?,
            b',' if depth == 0 => {
                let slice = inner[start..i].trim_ascii();
                if slice.is_empty() {
                    return None;
                }
                out.push(slice);
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = (!in_str && depth == 0).then(|| inner[start..].trim_ascii()).filter(|t| !t.is_empty())?;
    out.push(tail);
    Some(out)
}

impl Index {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let slices = json_array_elements(bytes)?;
        let cap = slices.len();
        let mut index = Index {
            entries: Vec::with_capacity(cap),
            anilist: HashMap::with_capacity(cap),
            mal: HashMap::with_capacity(cap),
            kitsu: HashMap::with_capacity(cap),
            imdb: HashMap::with_capacity(cap / 2),
            imdb_all: HashMap::with_capacity(cap / 2),
            tmdb_tv_all: HashMap::with_capacity(cap / 3),
            tmdb_movie_all: HashMap::with_capacity(cap / 6),
            skipped: 0,
        };
        for elem in slices {
            let Ok(raw) = serde_json::from_slice::<Raw>(elem) else {
                serde_json::from_slice::<serde::de::IgnoredAny>(elem).ok()?;
                index.skipped += 1;
                continue;
            };
            let is_movie = raw.ty.as_deref() == Some("MOVIE")
                || raw.themoviedb_id.as_ref().is_some_and(|t| t.tv.is_none() && t.movie.is_some());
            let m = AnimeMapping::from(raw);
            let i = index.entries.len();
            for (map, id) in
                [(&mut index.anilist, m.anilist_id), (&mut index.mal, m.mal_id), (&mut index.kitsu, m.kitsu_id)]
            {
                if let Some(id) = id {
                    map.entry(id).or_insert(i);
                }
            }
            if let Some(imdb) = &m.imdb_id {
                if index.imdb.get(imdb).is_none_or(|&j| rank(&m) < rank(&index.entries[j])) {
                    index.imdb.insert(imdb.clone(), i);
                }
                index.imdb_all.entry(imdb.clone()).or_default().push(i);
            }
            if let Some(tmdb) = m.themoviedb_id {
                let target = if is_movie { &mut index.tmdb_movie_all } else { &mut index.tmdb_tv_all };
                target.entry(tmdb).or_default().push(i);
            }
            index.entries.push(m);
        }
        let entries = &index.entries;
        for group in
            index.imdb_all.values_mut().chain(index.tmdb_tv_all.values_mut()).chain(index.tmdb_movie_all.values_mut())
        {
            group.sort_by_key(|&i| rank(&entries[i]));
        }
        if index.skipped > 0 {
            tracing::warn!("anime lists: {} entries skipped", index.skipped);
        }
        (!index.entries.is_empty()).then_some(index)
    }

    fn find(&self, key: &AnimeKey) -> Option<&AnimeMapping> {
        let i = match key {
            AnimeKey::Anilist(id) => self.anilist.get(id),
            AnimeKey::Mal(id) => self.mal.get(id),
            AnimeKey::Kitsu(id) => self.kitsu.get(id),
            AnimeKey::Imdb(id) => self.imdb.get(id),
        }?;
        self.entries.get(*i)
    }

    fn collect_entries(&self, idxs: Option<&Vec<usize>>) -> Vec<AnimeMapping> {
        idxs.map(|v| v.iter().filter_map(|&i| self.entries.get(i).cloned()).collect()).unwrap_or_default()
    }
}

fn rank(m: &AnimeMapping) -> (bool, u32, u32) {
    let season = m.season.and_then(|s| s.tvdb.or(s.tmdb)).unwrap_or(1);
    (m.ty.as_deref() != Some("TV"), season, m.anilist_id.unwrap_or(u32::MAX))
}

#[derive(Default)]
struct State {
    index: Option<Index>,
    fetched: Option<SystemTime>,
    tried: Option<SystemTime>,
}

pub struct AnimeLists {
    path: PathBuf,
    url: String,
    http: reqwest::Client,
    state: RwLock<State>,
}

impl AnimeLists {
    /// Keeps its file in `cache_dir` (the app's cache folder).
    pub fn new(cache_dir: PathBuf) -> Self {
        Self::with_url(cache_dir, URL)
    }

    /// Reuses an existing shared HTTP connection pool.
    pub fn with_client(cache_dir: PathBuf, http: reqwest::Client) -> Self {
        Self { path: cache_dir.join(FILE), url: URL.into(), http, state: RwLock::default() }
    }

    fn with_url(cache_dir: PathBuf, url: &str) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(60))
            .http2_adaptive_window(true)
            .user_agent(concat!("polarity/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self { url: url.into(), ..Self::with_client(cache_dir, http) }
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub async fn find(&self, key: &AnimeKey) -> Option<AnimeMapping> {
        self.find_at(key, SystemTime::now()).await
    }

    fn refresh_due(state: &State, now: SystemTime) -> bool {
        state.fetched.is_none_or(|t| age(now, t) >= TTL) && state.tried.is_none_or(|t| age(now, t) >= RETRY)
    }

    async fn with_index<T>(&self, now: SystemTime, f: impl FnOnce(Option<&Index>) -> T) -> T {
        {
            let state = self.state.read().await;
            if state.index.is_some() && !Self::refresh_due(&state, now) {
                return f(state.index.as_ref());
            }
        }
        let mut state = self.state.write().await;
        if state.index.is_none() {
            self.load(&mut state).await;
        }
        if Self::refresh_due(&state, now) {
            state.tried = Some(now);
            if let Some(index) = self.download().await {
                *state = State { index: Some(index), fetched: Some(now), tried: Some(now) };
            }
        }
        f(state.index.as_ref())
    }

    pub async fn warm(&self) {
        self.with_index(SystemTime::now(), |_| ()).await;
    }

    pub async fn find_all_for_imdb(&self, imdb_id: &str) -> Vec<AnimeMapping> {
        self.with_index(SystemTime::now(), |idx| {
            idx.map_or_else(Vec::new, |i| i.collect_entries(i.imdb_all.get(imdb_id)))
        })
        .await
    }

    pub async fn find_all_for_tmdb(&self, ty: &str, tmdb_id: u32) -> Vec<AnimeMapping> {
        self.with_index(SystemTime::now(), |idx| {
            idx.map_or_else(Vec::new, |i| {
                let map = if ty == "movie" { &i.tmdb_movie_all } else { &i.tmdb_tv_all };
                i.collect_entries(map.get(&tmdb_id))
            })
        })
        .await
    }

    pub async fn is_anime_imdb(&self, imdb_id: &str) -> bool {
        self.with_index(SystemTime::now(), |idx| idx.is_some_and(|i| i.imdb_all.contains_key(imdb_id))).await
    }

    pub async fn find_for_season(&self, imdb_id: &str, season: u32) -> Option<AnimeMapping> {
        let all = self.find_all_for_imdb(imdb_id).await;
        all.iter().find(|m| m.season.and_then(|s| s.tmdb.or(s.tvdb)) == Some(season)).or_else(|| all.first()).cloned()
    }

    async fn find_at(&self, key: &AnimeKey, now: SystemTime) -> Option<AnimeMapping> {
        self.with_index(now, |idx| idx?.find(key).cloned()).await
    }

    pub async fn clear(&self) {
        *self.state.write().await = State::default();
        let _ = tokio::fs::remove_file(&self.path).await;
    }

    pub async fn size(&self) -> u64 {
        tokio::fs::metadata(&self.path).await.map_or(0, |m| m.len())
    }

    async fn load(&self, state: &mut State) {
        let Ok(bytes) = tokio::fs::read(&self.path).await else { return };
        let modified = tokio::fs::metadata(&self.path).await.and_then(|m| m.modified()).ok();
        if let Ok(Some(index)) = tokio::task::spawn_blocking(move || Index::parse(&bytes)).await {
            state.index = Some(index);
            state.fetched = modified;
        }
    }

    async fn download(&self) -> Option<Index> {
        let bytes = self.http.get(&self.url).send().await.ok()?.error_for_status().ok()?.bytes().await.ok()?.to_vec();
        let (index, bytes) =
            tokio::task::spawn_blocking(move || Index::parse(&bytes).map(|i| (i, bytes))).await.ok()??;
        write_atomic(&self.path, &bytes).await;
        Some(index)
    }
}

fn age(now: SystemTime, then: SystemTime) -> Duration {
    now.duration_since(then).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::test_support::{serve, temp_dir};

    const LIST: &str = r#"[
        {"type":"TV","anidb_id":69,"anilist_id":21,"imdb_id":["tt0000102"],"kitsu_id":12,"mal_id":21,"themoviedb_id":{"tv":37854},"tvdb_id":81797},
        {"type":"TV","anilist_id":21087,"mal_id":31240,"imdb_id":["tt0000109"],"themoviedb_id":{"tv":65844},"tvdb_id":305089,"season":{"tvdb":2,"tmdb":2},"episode_offset":{"tvdb":12}},
        {"type":"TV","anilist_id":20623,"mal_id":28171,"imdb_id":["tt0000109"],"themoviedb_id":{"tv":65844},"tvdb_id":305089,"season":{"tvdb":1,"tmdb":1}},
        {"type":"MOVIE","anilist_id":1,"imdb_id":["tt0000109"],"themoviedb_id":{"movie":9}},
        {"type":"TV","anilist_id":"not a number"},
        {"type":"ONA","kitsu_id":46000,"mal_id":50000}
    ]"#;

    async fn serve_list(body: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let (base, hits) = serve(move |_| (if body.is_empty() { 500 } else { 200 }, body.to_owned())).await;
        (format!("{base}/list.json"), hits)
    }

    #[test]
    fn lookups_by_every_id() {
        let index = Index::parse(LIST.as_bytes()).unwrap();
        assert_eq!(index.entries.len(), 5, "the malformed entry is skipped");
        let one_piece = index.find(&AnimeKey::Anilist(21)).unwrap();
        assert_eq!(
            (one_piece.imdb_id.as_deref(), one_piece.themoviedb_id, one_piece.thetvdb_id, one_piece.kitsu_id),
            (Some("tt0000102"), Some(37854), Some(81797), Some(12))
        );
        assert_eq!(
            (index.find(&AnimeKey::Mal(21)), index.find(&AnimeKey::Kitsu(12))),
            (Some(one_piece), Some(one_piece))
        );
        assert_eq!(index.find(&AnimeKey::Kitsu(46000)).unwrap().mal_id, Some(50000));
        assert_eq!(index.find(&AnimeKey::Anilist(999)), None);
        assert_eq!(index.find(&AnimeKey::Imdb("tt0000109".into())).unwrap().anilist_id, Some(20623));
        assert_eq!(index.find(&AnimeKey::Anilist(1)).unwrap().themoviedb_id, Some(9));
        assert!(Index::parse(b"{}").is_none() && Index::parse(b"[]").is_none());

        let group = index.collect_entries(index.imdb_all.get("tt0000109"));
        assert_eq!(group.iter().map(|m| m.anilist_id).collect::<Vec<_>>(), vec![Some(20623), Some(21087), Some(1)]);
        assert!(index.imdb_all.contains_key("tt0000109") && !index.imdb_all.contains_key("tt9999999"));
        assert_eq!(index.collect_entries(index.tmdb_tv_all.get(&65844)).len(), 2);
        assert_eq!(index.collect_entries(index.tmdb_movie_all.get(&9)).len(), 1);
    }

    const LIVE: &str = r#"[
        {"type":"MOVIE","anidb_id":9001,"anilist_id":90001,"imdb_id":["tt0000201"],"kitsu_id":9101,"mal_id":90101,"themoviedb_id":{"movie":[900201]}},
        {"type":"MOVIE","anilist_id":90002,"imdb_id":["tt0000202","tt0000203"],"themoviedb_id":{"movie":[900202,900203]}},
        {"type":"TV","anidb_id":9003,"anilist_id":90003,"imdb_id":["tt0000204"],"themoviedb_id":{"tv":900204},"tvdb_id":900304,"season":{"tvdb":1,"tmdb":1},"episode_offset":{"tvdb":0,"tmdb":0}},
        {"type":"SPECIAL","anilist_id":90004,"themoviedb_id":{"movie":[]}}
    ]"#;

    #[test]
    fn films_with_a_list_of_tmdb_ids() {
        let index = Index::parse(LIVE.as_bytes()).unwrap();
        assert_eq!(index.skipped, 0);
        let film = index.find(&AnimeKey::Anilist(90001)).unwrap();
        assert_eq!((film.imdb_id.as_deref(), film.themoviedb_id), (Some("tt0000201"), Some(900201)));
        assert_eq!(index.find(&AnimeKey::Imdb("tt0000201".into())), Some(film));
        assert_eq!(index.find(&AnimeKey::Anilist(90002)).unwrap().themoviedb_id, Some(900202));
        assert_eq!(index.find(&AnimeKey::Anilist(90003)).unwrap().themoviedb_id, Some(900204));
        assert_eq!(index.find(&AnimeKey::Anilist(90004)).unwrap().themoviedb_id, None);
        assert_eq!(Index::parse(LIST.as_bytes()).unwrap().skipped, 1);
    }

    #[test]
    fn named_like_anizip() {
        let index = Index::parse(LIST.as_bytes()).unwrap();
        assert_eq!(
            serde_json::to_string(index.find(&AnimeKey::Anilist(21087)).unwrap()).unwrap(),
            r#"{"type":"TV","anilist_id":21087,"mal_id":31240,"imdb_id":"tt0000109","themoviedb_id":65844,"thetvdb_id":305089,"season":{"tvdb":2,"tmdb":2},"episode_offset":{"tvdb":12}}"#
        );
    }

    #[tokio::test]
    async fn downloaded_once_then_weekly() {
        let (url, hits) = serve_list(LIST).await;
        let d = temp_dir("lists-weekly");
        let lists = AnimeLists::with_url(d.clone(), &url);
        let t0 = SystemTime::now();
        assert!(lists.find_at(&AnimeKey::Anilist(21), t0).await.is_some());
        assert!(lists.find_at(&AnimeKey::Mal(28171), t0 + Duration::from_secs(60)).await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(lists.size().await > 0);

        let again = AnimeLists::with_url(d.clone(), &url);
        assert!(again.find_at(&AnimeKey::Anilist(21), t0 + Duration::from_secs(60)).await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        again.find_at(&AnimeKey::Anilist(21), t0 + TTL + Duration::from_secs(60)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        again.clear().await;
        assert_eq!(again.size().await, 0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn old_file_kept_when_download_fails() {
        let (good, _) = serve_list(LIST).await;
        let d = temp_dir("lists-stale");
        let t0 = SystemTime::now();
        AnimeLists::with_url(d.clone(), &good).find_at(&AnimeKey::Anilist(21), t0).await;

        let (bad, hits) = serve_list("").await;
        let lists = AnimeLists::with_url(d.clone(), &bad);
        let later = t0 + TTL + Duration::from_secs(60);
        assert!(lists.find_at(&AnimeKey::Anilist(21), later).await.is_some());
        assert!(lists.find_at(&AnimeKey::Anilist(21), later + Duration::from_secs(60)).await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        lists.find_at(&AnimeKey::Anilist(21), later + RETRY).await;
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert!(AnimeLists::with_url(d.clone(), &bad).find_at(&AnimeKey::Mal(21), t0).await.is_some());
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn nothing_without_file_or_network() {
        let (bad, _) = serve_list("").await;
        assert_eq!(AnimeLists::with_url(temp_dir("lists-none"), &bad).find(&AnimeKey::Anilist(21)).await, None);
    }
}
