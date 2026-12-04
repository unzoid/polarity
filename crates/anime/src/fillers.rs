//! Filler and recap episodes of an anime, by MyAnimeList id, for the episode
//! badges and "Skip filler". Cached in `fillers.json` for 24 hours, with a 30-day
//! stale fallback and bounded entry count.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::{now_unix, write_atomic};

/// How long an answer is used before asking again.
pub const TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// How long an answer is kept as a fallback for when both sites are down.
pub const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Shows kept at most; the ones fetched longest ago go first.
pub const MAX_ENTRIES: usize = 500;

const FILE: &str = "fillers.json";
const VERSION: u32 = 1;
const JIKAN: &str = "https://api.jikan.moe/v4";
const ANIMEFILLERLIST: &str = "https://www.animefillerlist.com/shows";
const MAX_PAGES: u32 = 30;
const MAX_RETRIES: u32 = 5;

/// Which episodes (by number) are filler and which are recaps.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeFlags {
    pub filler: Vec<u32>,
    pub recap: Vec<u32>,
    /// Who said so; `None` when nothing is known (never fetched, both down).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Jikan,
    AnimeFillerList,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    fetched_at: u64,
    #[serde(flatten)]
    flags: EpisodeFlags,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    entries: BTreeMap<u32, Entry>,
}

pub struct Fillers {
    path: PathBuf,
    http: reqwest::Client,
    jikan: String,
    animefillerlist: String,
    pace: Duration,
    backoff: Duration,
    cache: Mutex<Option<BTreeMap<u32, Entry>>>,
}

impl Fillers {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self::with_endpoints(cache_dir, JIKAN, ANIMEFILLERLIST)
    }

    pub fn with_client(cache_dir: PathBuf, http: reqwest::Client) -> Self {
        Self {
            path: cache_dir.join(FILE),
            http,
            jikan: JIKAN.into(),
            animefillerlist: ANIMEFILLERLIST.into(),
            pace: Duration::from_millis(400),
            backoff: Duration::from_millis(1500),
            cache: Mutex::new(None),
        }
    }

    fn with_endpoints(cache_dir: PathBuf, jikan: &str, animefillerlist: &str) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .http2_adaptive_window(true)
            .user_agent(concat!("polarity/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self { jikan: jikan.into(), animefillerlist: animefillerlist.into(), ..Self::with_client(cache_dir, http) }
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub async fn get(&self, mal_id: u32, slugs: &[String]) -> EpisodeFlags {
        self.get_at(mal_id, slugs, now_unix()).await
    }

    async fn get_at(&self, mal_id: u32, slugs: &[String], now: u64) -> EpisodeFlags {
        let kept = self.with_cache(|c| c.get(&mal_id).cloned()).await;
        if let Some(e) = kept.as_ref().filter(|e| now.saturating_sub(e.fetched_at) < TTL.as_secs()) {
            return e.flags.clone();
        }
        match self.fetch(mal_id, slugs).await {
            Some(flags) => {
                let entry = Entry { fetched_at: now, flags: flags.clone() };
                if let Ok(bytes) = self
                    .with_cache(|c| {
                        c.insert(mal_id, entry);
                        prune(c, now);
                        serde_json::to_vec(&CacheFile { version: VERSION, entries: c.clone() })
                    })
                    .await
                {
                    write_atomic(&self.path, &bytes).await;
                }
                flags
            }
            None => kept.map_or_else(EpisodeFlags::default, |e| e.flags),
        }
    }

    pub async fn clear(&self) {
        *self.cache.lock().await = Some(BTreeMap::new());
        let _ = tokio::fs::remove_file(&self.path).await;
    }

    pub async fn size(&self) -> u64 {
        tokio::fs::metadata(&self.path).await.map_or(0, |m| m.len())
    }

    async fn with_cache<T>(&self, f: impl FnOnce(&mut BTreeMap<u32, Entry>) -> T) -> T {
        let mut cache = self.cache.lock().await;
        if cache.is_none() {
            *cache = Some(self.read().await);
        }
        f(cache.as_mut().unwrap())
    }

    async fn read(&self) -> BTreeMap<u32, Entry> {
        let Ok(bytes) = tokio::fs::read(&self.path).await else { return BTreeMap::new() };
        serde_json::from_slice::<CacheFile>(&bytes).ok().filter(|f| f.version == VERSION).map_or_default(|f| f.entries)
    }

    /// Jikan's answer (when a custom endpoint is configured), or animefillerlist.com's.
    async fn fetch(&self, mal_id: u32, slugs: &[String]) -> Option<EpisodeFlags> {
        let jikan = if self.jikan == JIKAN { None } else { self.jikan(mal_id).await };
        if jikan.as_ref().is_some_and(|f| !f.filler.is_empty() || slugs.is_empty()) {
            return jikan;
        }
        match self.animefillerlist(slugs).await {
            Some(filler) if !filler.is_empty() => {
                Some(EpisodeFlags { filler, recap: Vec::new(), source: Some(Source::AnimeFillerList) })
            }
            _ => jikan,
        }
    }

    async fn jikan(&self, mal_id: u32) -> Option<EpisodeFlags> {
        let mut flags = EpisodeFlags { source: Some(Source::Jikan), ..Default::default() };
        let (mut page, mut retries) = (1, 0);
        while page <= MAX_PAGES {
            let url = format!("{}/anime/{mal_id}/episodes?page={page}", self.jikan);
            let res =
                self.http.get(url).timeout(Duration::from_secs(if page == 1 { 6 } else { 12 })).send().await.ok()?;
            match res.status().as_u16() {
                429 if retries < MAX_RETRIES => {
                    retries += 1;
                    tokio::time::sleep(self.backoff).await;
                    continue;
                }
                404 => return Some(flags),
                s if !(200..300).contains(&s) => return None,
                _ => {}
            }
            let body: JikanPage = res.json().await.ok()?;
            for e in body.data {
                if e.filler == Some(true) {
                    flags.filler.push(e.mal_id);
                }
                if e.recap == Some(true) {
                    flags.recap.push(e.mal_id);
                }
            }
            if !body.pagination.has_next_page {
                return Some(flags);
            }
            page += 1;
            tokio::time::sleep(self.pace).await;
        }
        Some(flags)
    }

    async fn animefillerlist(&self, slugs: &[String]) -> Option<Vec<u32>> {
        let mut reached = false;
        for slug in slugs.iter().filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) {
            let url = format!("{}/{slug}", self.animefillerlist);
            let Ok(res) = self.http.get(url).timeout(Duration::from_secs(10)).send().await else { continue };
            reached = true;
            if res.status().is_success() {
                if let Some(eps) = res.text().await.ok().and_then(|html| parse_animefillerlist(&html)) {
                    return Some(eps);
                }
            }
        }
        reached.then(Vec::new)
    }
}

#[derive(Deserialize)]
struct JikanPage {
    pagination: JikanPagination,
    data: Vec<JikanEpisode>,
}

#[derive(Deserialize)]
struct JikanPagination {
    has_next_page: bool,
}

#[derive(Deserialize)]
struct JikanEpisode {
    mal_id: u32,
    filler: Option<bool>,
    recap: Option<bool>,
}

fn prune(entries: &mut BTreeMap<u32, Entry>, now: u64) {
    entries.retain(|_, e| now.saturating_sub(e.fetched_at) < KEEP.as_secs());
    if entries.len() > MAX_ENTRIES {
        let mut ages: Vec<(u64, u32)> = entries.iter().map(|(&id, e)| (e.fetched_at, id)).collect();
        ages.sort_unstable();
        for &(_, id) in &ages[..ages.len() - MAX_ENTRIES] {
            entries.remove(&id);
        }
    }
}

fn parse_animefillerlist(html: &str) -> Option<Vec<u32>> {
    let list = html.split(r#"<div class="filler">"#).nth(1)?.split(r#"<span class="Episodes">"#).nth(1)?;
    let list = &list[..list.find("</span>")?];
    let mut out = Vec::new();
    for part in list.split("</a>") {
        let Some(text) = part.rsplit('>').next() else { continue };
        let mut ends = text.trim().splitn(2, '-').map(|n| n.trim().parse::<u32>());
        match (ends.next(), ends.next()) {
            (Some(Ok(a)), None) => out.push(a),
            (Some(Ok(a)), Some(Ok(b))) if b >= a && b - a < 2000 => out.extend(a..=b),
            _ => {}
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;
    use crate::test_support::{serve, temp_dir};

    const DAY: u64 = 24 * 60 * 60;
    const T0: u64 = 1_800_000_000;
    const AFL_PAGE: &str = r#"<div class="filler"><span class="Label">Filler Episodes:</span><span class="Episodes"><a href="javascript://" onclick="jumpToNum(33);">33</a>, <a href="x">64-66</a></span></div>"#;

    fn fillers(dir: PathBuf, jikan: &str, afl: &str) -> Fillers {
        Fillers { pace: Duration::ZERO, backoff: Duration::ZERO, ..Fillers::with_endpoints(dir, jikan, afl) }
    }

    fn page(eps: &[(u32, bool, bool)], next: bool) -> String {
        let data: Vec<_> = eps
            .iter()
            .map(|(n, f, r)| serde_json::json!({ "mal_id": n, "filler": f, "recap": r, "title": "x" }))
            .collect();
        serde_json::json!({ "pagination": { "has_next_page": next }, "data": data }).to_string()
    }

    #[test]
    fn parses_animefillerlist_ranges() {
        assert_eq!(parse_animefillerlist(AFL_PAGE), Some(vec![33, 64, 65, 66]));
        assert_eq!(parse_animefillerlist("<html>no list</html>"), None);
    }

    #[tokio::test]
    async fn jikan_pages_and_rate_limit() {
        let tries = Arc::new(AtomicUsize::new(0));
        let t = tries.clone();
        let (jikan, _) = serve(move |path| match path {
            "/anime/20/episodes?page=1" => (200, page(&[(1, false, false), (2, true, false), (3, false, true)], true)),
            "/anime/20/episodes?page=2" if t.fetch_add(1, Ordering::SeqCst) == 0 => (429, String::new()),
            "/anime/20/episodes?page=2" => (200, page(&[(101, true, false), (102, false, false)], false)),
            _ => (404, String::new()),
        })
        .await;
        let flags = fillers(temp_dir("pages"), &jikan, "http://127.0.0.1:9").get_at(20, &[], T0).await;
        assert_eq!(
            (flags.filler, flags.recap, flags.source, tries.load(Ordering::SeqCst)),
            (vec![2, 101], vec![3], Some(Source::Jikan), 2)
        );
    }

    #[tokio::test]
    async fn cached_for_a_day_on_disk() {
        let (jikan, hits) = serve(|_| (200, page(&[(5, true, false)], false))).await;
        let d = temp_dir("ttl");
        let f = fillers(d.clone(), &jikan, "http://127.0.0.1:9");
        assert_eq!(f.get_at(1, &[], T0).await.filler, vec![5]);
        assert_eq!(f.get_at(1, &[], T0 + DAY - 1).await.filler, vec![5]);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(f.size().await > 0);

        let again = fillers(d.clone(), &jikan, "http://127.0.0.1:9");
        assert_eq!(again.get_at(1, &[], T0 + 60).await.filler, vec![5]);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        again.get_at(1, &[], T0 + DAY).await;
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        again.clear().await;
        assert_eq!(again.size().await, 0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn stale_answer_when_both_sites_are_down() {
        let (jikan, _) = serve(|_| (200, page(&[(7, true, false)], false))).await;
        let d = temp_dir("stale");
        fillers(d.clone(), &jikan, "http://127.0.0.1:9").get_at(1, &[], T0).await;
        let (down, _) = serve(|_| (503, String::new())).await;
        let offline = fillers(d.clone(), &down, &down);
        let slugs = vec!["kazeori".to_string()];
        assert_eq!(offline.get_at(1, &slugs, T0 + 2 * DAY).await.filler, vec![7]);
        assert_eq!(offline.get_at(2, &slugs, T0 + 2 * DAY).await, EpisodeFlags::default());
        assert!(!offline.with_cache(|c| c.contains_key(&2)).await);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn animefillerlist_when_jikan_knows_no_filler() {
        let (jikan, _) = serve(|_| (200, page(&[(1, false, true)], false))).await;
        let (afl, _) =
            serve(|path| if path == "/kazeori" { (200, AFL_PAGE.to_owned()) } else { (404, String::new()) }).await;
        let slugs = vec!["bad slug!".into(), "kazeori-tv".into(), "kazeori".into()];
        let flags = fillers(temp_dir("afl"), &jikan, &afl).get_at(1, &slugs, T0).await;
        assert_eq!((flags.filler, flags.source), (vec![33, 64, 65, 66], Some(Source::AnimeFillerList)));

        let flags = fillers(temp_dir("afl2"), &jikan, &afl).get_at(1, &["paleblade".into()], T0).await;
        assert_eq!((flags.filler.len(), flags.recap, flags.source), (0, vec![1], Some(Source::Jikan)));
    }

    #[test]
    fn prune_drops_old_then_oldest() {
        let entry = |at| Entry { fetched_at: at, flags: EpisodeFlags::default() };
        let mut m: BTreeMap<u32, Entry> = (0..MAX_ENTRIES as u32 + 10).map(|i| (i, entry(T0 + i as u64))).collect();
        m.insert(9999, entry(T0 - KEEP.as_secs() - 1 + 1000));
        prune(&mut m, T0 + 1000);
        assert_eq!(m.len(), MAX_ENTRIES);
        assert!(!m.contains_key(&9999) && !m.contains_key(&9) && m.contains_key(&10));
    }

    #[test]
    fn file_format() {
        let entries = BTreeMap::from([(
            20,
            Entry {
                fetched_at: T0,
                flags: EpisodeFlags { filler: vec![2], recap: vec![], source: Some(Source::Jikan) },
            },
        )]);
        assert_eq!(
            serde_json::to_string(&CacheFile { version: VERSION, entries }).unwrap(),
            r#"{"version":1,"entries":{"20":{"fetchedAt":1800000000,"filler":[2],"recap":[],"source":"jikan"}}}"#
        );
    }
}
