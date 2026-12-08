//! Filler and recap episodes of an anime, by MyAnimeList id, for the episode
//! badges and "Skip filler". Cached in `fillers.json` for 24 hours, with a 30-day
//! stale fallback and bounded entry count.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, OnceCell, RwLock};
use tokio::task::JoinSet;

use crate::now_unix;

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
/// Maximum concurrent slug probes against animefillerlist.com.
const MAX_CONCURRENT_SLUGS: usize = 4;
const MAX_SLUGS: usize = 6;
const AFL_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_JIKAN_PAGE_BYTES: usize = 4 << 20;
const MAX_AFL_HTML_BYTES: usize = 4 << 20;
const MAX_FILLERS_CACHE_BYTES: usize = 8 << 20;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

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

/// Borrowed serializer avoiding a full 500-entry `BTreeMap` deep clone on every cache write.
#[derive(Serialize)]
struct CacheFileRef<'a> {
    version: u32,
    entries: &'a BTreeMap<u32, Entry>,
}

pub struct Fillers {
    path: PathBuf,
    http: reqwest::Client,
    jikan: String,
    animefillerlist: String,
    pace: Duration,
    backoff: Duration,
    /// Loaded from the file on first use; `RwLock` lets concurrent cache hits proceed in parallel.
    cache: RwLock<Option<BTreeMap<u32, Entry>>>,
    /// Serializes disk writes so concurrent misses never corrupt `.tmp` or reorder snapshots.
    write_lock: Mutex<()>,
    /// Per-`mal_id` singleflight coalescing so concurrent callers share one upstream fetch.
    inflight: std::sync::Mutex<HashMap<u32, Arc<OnceCell<EpisodeFlags>>>>,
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
            cache: RwLock::new(None),
            write_lock: Mutex::new(()),
            inflight: std::sync::Mutex::new(HashMap::new()),
        }
    }

    fn with_endpoints(cache_dir: PathBuf, jikan: &str, animefillerlist: &str) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(90))
            .http2_adaptive_window(true)
            .redirect(reqwest::redirect::Policy::limited(5))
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
        let kept = self.read_entry(mal_id).await;
        if let Some(e) = &kept {
            if now.saturating_sub(e.fetched_at) < TTL.as_secs() {
                return e.flags.clone();
            }
        }

        // Singleflight coalescing per `mal_id` so concurrent callers share one fetch.
        let (cell, is_owner) = {
            let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = map.get(&mal_id) {
                (Arc::clone(existing), false)
            } else {
                let c = Arc::new(OnceCell::new());
                map.insert(mal_id, Arc::clone(&c));
                (c, true)
            }
        };
        let _cleanup = InflightGuard { map: &self.inflight, key: mal_id, cell: Arc::clone(&cell), active: is_owner };

        cell.get_or_init(|| async {
            // Re-check cache once inside the flight in case an earlier flight just populated it.
            if let Some(e) = self.read_entry(mal_id).await {
                if now.saturating_sub(e.fetched_at) < TTL.as_secs() {
                    return e.flags;
                }
            }
            match self.fetch(mal_id, slugs).await {
                Some(flags) => {
                    let entry = Entry { fetched_at: now, flags: flags.clone() };
                    self.store_and_flush(mal_id, entry, now).await;
                    flags
                }
                None => kept.as_ref().map(|e| e.flags.clone()).unwrap_or_default(),
            }
        })
        .await
        .clone()
    }

    pub async fn clear(&self) {
        let _w = self.write_lock.lock().await;
        {
            let mut cache = self.cache.write().await;
            *cache = Some(BTreeMap::new());
        }
        self.inflight.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let _ = tokio::fs::remove_file(&self.path).await;
    }

    pub async fn size(&self) -> u64 {
        tokio::fs::metadata(&self.path).await.map_or(0, |m| m.len())
    }

    async fn ensure_loaded(&self) {
        if self.cache.read().await.is_some() {
            return;
        }
        // Load outside the cache write lock; serialize disk initialization with `write_lock`.
        let _w = self.write_lock.lock().await;
        if self.cache.read().await.is_some() {
            return;
        }
        let entries = self.read().await;
        let mut cache = self.cache.write().await;
        if cache.is_none() {
            *cache = Some(entries);
        }
    }

    async fn read_entry(&self, mal_id: u32) -> Option<Entry> {
        self.ensure_loaded().await;
        let cache = self.cache.read().await;
        cache.as_ref()?.get(&mal_id).cloned()
    }

    #[cfg(test)]
    async fn with_cache<T>(&self, f: impl FnOnce(&mut BTreeMap<u32, Entry>) -> T) -> T {
        self.ensure_loaded().await;
        let mut cache = self.cache.write().await;
        f(cache.as_mut().unwrap())
    }

    /// Inserts `entry`, prunes, serializes without cloning `BTreeMap`, and atomically flushes to disk.
    async fn store_and_flush(&self, mal_id: u32, entry: Entry, now: u64) {
        self.ensure_loaded().await;
        // Hold `write_lock` across serialize + rename so concurrent misses never reorder snapshots.
        let _w = self.write_lock.lock().await;
        let bytes = {
            let mut cache = self.cache.write().await;
            let map = cache.get_or_insert_with(BTreeMap::new);
            map.insert(mal_id, entry);
            prune(map, now);
            serde_json::to_vec(&CacheFileRef { version: VERSION, entries: map }).ok()
        };
        if let Some(bytes) = bytes {
            self.write(&bytes).await;
        }
    }

    /// The file's entries; none if it is missing, unreadable or from another version.
    async fn read(&self) -> BTreeMap<u32, Entry> {
        let Some(bytes) = crate::read_file_capped_async(&self.path, MAX_FILLERS_CACHE_BYTES).await else {
            return BTreeMap::new();
        };
        tokio::task::spawn_blocking(move || match serde_json::from_slice::<CacheFile>(&bytes) {
            Ok(f) if f.version == VERSION => f.entries,
            _ => BTreeMap::new(),
        })
        .await
        .unwrap_or_default()
    }

    /// Replaces the file in one atomic step using a unique temp path so crashes or races never corrupt it.
    async fn write(&self, bytes: &[u8]) {
        if let Some(dir) = self.path.parent() {
            let _ = tokio::fs::create_dir_all(dir).await;
        }
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = self.path.with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
        if tokio::fs::write(&tmp, bytes).await.is_err() || tokio::fs::rename(&tmp, &self.path).await.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
        }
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
            // Reachable authoritative empty/404 response: keep Jikan's answer if we have one (e.g. recaps),
            // otherwise cache the empty result so non-filler shows don't re-probe on every visit.
            Some(_) => jikan.or_else(|| {
                Some(EpisodeFlags { filler: Vec::new(), recap: Vec::new(), source: Some(Source::AnimeFillerList) })
            }),
            // Unreachable / 5xx: fall back to Jikan if available, else None (do not cache).
            None => jikan,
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
                    let wait = if self.backoff.is_zero() {
                        Duration::ZERO
                    } else {
                        res.headers()
                            .get("retry-after")
                            .and_then(|v| v.to_str().ok())
                            .and_then(|s| s.parse::<u64>().ok())
                            .map(|s| Duration::from_secs(s.min(10)))
                            .unwrap_or_else(|| self.backoff.saturating_mul(retries))
                    };
                    tokio::time::sleep(wait).await;
                    continue;
                }
                404 => return Some(flags),
                s if !(200..300).contains(&s) => return None,
                _ => {}
            }
            let raw = crate::read_response_capped(res, MAX_JIKAN_PAGE_BYTES).await.ok()?;
            let body: JikanPage = serde_json::from_slice(&raw).ok()?;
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

    /// Filler episodes from the highest-priority slug animefillerlist.com has a list for:
    /// `Some(vec![])` if the site answered authoritatively (200/404/410) with no filler list,
    /// `None` if the site was unreachable or returned 5xx/429.
    ///
    /// Probes valid deduplicated slugs concurrently (bounded to [`MAX_CONCURRENT_SLUGS`]) so
    /// multi-title misses take ~1 RTT instead of N × timeout.
    async fn animefillerlist(&self, slugs: &[String]) -> Option<Vec<u32>> {
        let mut seen = HashSet::new();
        let valid: Vec<String> = slugs
            .iter()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
            .filter(|s| seen.insert(s.as_str()))
            .take(MAX_SLUGS)
            .cloned()
            .collect();

        if valid.is_empty() {
            return None;
        }

        enum ProbeResult {
            Hit(Vec<u32>),
            Empty,
            Down,
        }

        let n = valid.len();
        let mut outcomes: Vec<Option<ProbeResult>> = (0..n).map(|_| None).collect();
        let mut set: JoinSet<(usize, ProbeResult)> = JoinSet::new();
        let mut next_spawn = 0usize;

        let spawn_one = |set: &mut JoinSet<(usize, ProbeResult)>, idx: usize, slug: String| {
            let http = self.http.clone();
            let base = self.animefillerlist.clone();
            set.spawn(async move {
                let url = format!("{base}/{slug}");
                let Ok(res) = http.get(url).timeout(AFL_TIMEOUT).send().await else {
                    return (idx, ProbeResult::Down);
                };
                let status = res.status().as_u16();
                if status == 404 || status == 410 {
                    return (idx, ProbeResult::Empty);
                }
                if !(200..300).contains(&status) {
                    return (idx, ProbeResult::Down);
                }
                let Ok(raw) = crate::read_response_capped(res, MAX_AFL_HTML_BYTES).await else {
                    return (idx, ProbeResult::Down);
                };
                let html = String::from_utf8_lossy(&raw);
                match parse_animefillerlist(&html) {
                    Some(eps) => (idx, ProbeResult::Hit(eps)),
                    None => (idx, ProbeResult::Empty),
                }
            });
        };

        while next_spawn < n && next_spawn < MAX_CONCURRENT_SLUGS {
            spawn_one(&mut set, next_spawn, valid[next_spawn].clone());
            next_spawn += 1;
        }

        let mut authoritative = false;
        let mut any_down = false;
        while let Some(res) = set.join_next().await {
            match res {
                Ok((idx, outcome)) => {
                    match &outcome {
                        ProbeResult::Hit(_) | ProbeResult::Empty => authoritative = true,
                        ProbeResult::Down => any_down = true,
                    }
                    outcomes[idx] = Some(outcome);

                    // Check if the highest-priority unfinished prefix has resolved to a Hit!
                    let mut resolved_hit: Option<usize> = None;
                    for (i, slot) in outcomes.iter().enumerate() {
                        match slot {
                            Some(ProbeResult::Hit(_)) => {
                                resolved_hit = Some(i);
                                break;
                            }
                            Some(ProbeResult::Empty) | Some(ProbeResult::Down) => continue,
                            None => break,
                        }
                    }
                    if let Some(hit_idx) = resolved_hit {
                        set.abort_all();
                        if let Some(ProbeResult::Hit(eps)) = outcomes[hit_idx].take() {
                            return Some(eps);
                        }
                    }
                }
                Err(_) => any_down = true,
            }
            if next_spawn < n {
                spawn_one(&mut set, next_spawn, valid[next_spawn].clone());
                next_spawn += 1;
            }
        }

        for slot in outcomes {
            if let Some(ProbeResult::Hit(eps)) = slot {
                return Some(eps);
            }
        }
        (authoritative && !any_down).then(Vec::new)
    }
}

struct InflightGuard<'a> {
    map: &'a std::sync::Mutex<HashMap<u32, Arc<OnceCell<EpisodeFlags>>>>,
    key: u32,
    cell: Arc<OnceCell<EpisodeFlags>>,
    active: bool,
}

impl Drop for InflightGuard<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if map.get(&self.key).is_some_and(|c| Arc::ptr_eq(c, &self.cell)) {
            map.remove(&self.key);
        }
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
    let (_, block) = html.split_once(r#"<div class="filler">"#)?;
    let (_, list) = block.split_once(r#"<span class="Episodes">"#)?;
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
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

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

    #[tokio::test]
    async fn caches_negative_404_from_animefillerlist_when_jikan_skipped() {
        let (afl, hits) = serve(|_| (404, String::new())).await;
        let d = temp_dir("negcache");
        // Use production `JIKAN` constant so Jikan is skipped, matching live production behavior.
        let f = fillers(d.clone(), JIKAN, &afl);
        let slugs = vec!["no-fillers-show".to_string()];
        let first = f.get_at(42, &slugs, T0).await;
        assert!(first.filler.is_empty());
        assert_eq!(first.source, Some(Source::AnimeFillerList));
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Second call within TTL hits the cache (0 additional HTTP requests).
        let second = f.get_at(42, &slugs, T0 + 60).await;
        assert_eq!(second, first);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn partial_503_with_404_does_not_poison_negative_cache() {
        let (afl, _) = serve(|path| match path {
            "/miss-slug" => (404, String::new()),
            _ => (503, String::new()),
        })
        .await;
        let d = temp_dir("partial503");
        let f = fillers(d.clone(), JIKAN, &afl);
        let slugs = vec!["miss-slug".into(), "down-slug".into()];
        let res = f.get_at(99, &slugs, T0).await;
        assert_eq!(res, EpisodeFlags::default());
        assert!(!f.with_cache(|c| c.contains_key(&99)).await);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn probes_slugs_in_parallel_and_coalesces_concurrent_callers() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let afl = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let counter = counter.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    counter.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(80)).await;
                    let (status, body) = match path.as_str() {
                        "/hit-slug" => (200, AFL_PAGE),
                        _ => (404, ""),
                    };
                    let res = format!(
                        "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(res.as_bytes()).await;
                });
            }
        });

        let d = temp_dir("parallel");
        let f = Arc::new(fillers(d.clone(), JIKAN, &afl));
        let slugs = vec!["miss-1".into(), "miss-2".into(), "miss-3".into(), "hit-slug".into()];
        let start = std::time::Instant::now();
        let (a, b) = tokio::join!(f.get_at(77, &slugs, T0), f.get_at(77, &slugs, T0));
        // 4 sequential 80ms probes would take >= 320ms; parallel should finish in ~1 RTT (< 240ms).
        assert!(
            start.elapsed() < Duration::from_millis(240),
            "slugs were not probed in parallel: {:?}",
            start.elapsed()
        );
        assert_eq!(a.filler, vec![33, 64, 65, 66]);
        assert_eq!(b, a);
        // Singleflight coalescing: only 4 slug requests total (not 8!).
        assert_eq!(hits.load(Ordering::SeqCst), 4);
        let _ = std::fs::remove_dir_all(d);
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
