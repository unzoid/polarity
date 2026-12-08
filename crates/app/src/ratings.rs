//! Critics' and audience scores from elsewhere (Rotten Tomatoes, Metacritic,
//! Letterboxd, Trakt, TMDB, IMDb), for a title's page, each with a link to
//! the title on that site. Neither source is keyless, so both
//! are opt-in under Settings → Services:
//!
//! * MDBList (mdblist.com) — every score above, one request.
//! * OMDb (omdbapi.com) — Rotten Tomatoes and Metacritic, plus awards.
//!
//! With both keys, MDBList answers and OMDb fills what it left out. "Nothing
//! known" is an empty result, never an error.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::locks::Locked;

/// Scores move slowly; a few hours keeps revisits free and the free tiers' daily limits safe.
const TTL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ratings {
    /// Tomatometer, percent.
    pub rotten_tomatoes: Option<u32>,
    /// Rotten Tomatoes audience score (Popcornmeter), percent.
    pub audience: Option<u32>,
    /// Metascore, out of 100.
    pub metacritic: Option<u32>,
    /// Out of 5.
    pub letterboxd: Option<f64>,
    /// Percent.
    pub trakt: Option<u32>,
    /// Out of 10.
    pub imdb: Option<f64>,
    pub imdb_votes: Option<u64>,
    /// TMDB user score, percent.
    pub tmdb: Option<u32>,
    /// MyAnimeList user score, out of 10.
    pub mal: Option<f64>,
    /// The title's page on each site with a score, keyed like the fields above
    /// ("rottenTomatoes", "audience", "metacritic", "letterboxd", "trakt", "tmdb", "imdb", "mal").
    pub links: BTreeMap<&'static str, String>,
    /// "Won 3 Oscars. 120 wins & 300 nominations total."
    pub awards: Option<String>,
    /// Certification, e.g. "PG-13" or "TV-MA".
    pub rated: Option<String>,
}

impl Ratings {
    fn fill_from(&mut self, o: Ratings) {
        self.rotten_tomatoes = self.rotten_tomatoes.or(o.rotten_tomatoes);
        self.audience = self.audience.or(o.audience);
        self.metacritic = self.metacritic.or(o.metacritic);
        self.letterboxd = self.letterboxd.or(o.letterboxd);
        self.trakt = self.trakt.or(o.trakt);
        self.imdb = self.imdb.or(o.imdb);
        self.imdb_votes = self.imdb_votes.or(o.imdb_votes);
        self.tmdb = self.tmdb.or(o.tmdb);
        self.mal = self.mal.or(o.mal);
        for (k, v) in o.links {
            self.links.entry(k).or_insert(v);
        }
        self.awards = self.awards.take().or(o.awards);
        self.rated = self.rated.take().or(o.rated);
    }
}

pub struct RatingsClient {
    http: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, Ratings)>>,
    #[cfg(test)]
    pub(crate) base_override: Mutex<Option<String>>,
}

impl Default for RatingsClient {
    fn default() -> Self {
        Self::with_client(polar_addon::shared_http_client())
    }
}

fn hash_key(key: Option<&str>) -> String {
    let Some(k) = key else {
        return "-".into();
    };
    let digest = ring::digest::digest(&ring::digest::SHA256, k.as_bytes());
    let mut hex = String::with_capacity(16);
    for b in &digest.as_ref()[..8] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn ratings_cache_key(imdb_id: &str, ty: &str, mdblist: Option<&str>, omdb: Option<&str>) -> String {
    format!("{imdb_id}/{ty}/{}/{}", hash_key(mdblist), hash_key(omdb))
}

impl RatingsClient {
    pub fn with_client(http: reqwest::Client) -> Self {
        Self {
            http,
            cache: Mutex::new(HashMap::new()),
            #[cfg(test)]
            base_override: Mutex::new(None),
        }
    }

    pub async fn get(&self, imdb_id: &str, ty: &str, mdblist: Option<&str>, omdb: Option<&str>) -> Ratings {
        let mdblist = mdblist.map(str::trim).filter(|s| !s.is_empty());
        let omdb = omdb.map(str::trim).filter(|s| !s.is_empty());
        if !polar_index::is_valid_imdb_id(imdb_id) || (mdblist.is_none() && omdb.is_none()) {
            return Ratings::default();
        }
        let key = ratings_cache_key(imdb_id, ty, mdblist, omdb);
        if let Some((at, hit)) = self.cache.locked().get(&key) {
            if at.elapsed() < TTL {
                return hit.clone();
            }
        }
        let (a, b) = tokio::join!(
            async {
                match mdblist {
                    Some(k) => self.mdblist(imdb_id, ty, k).await,
                    None => None,
                }
            },
            async {
                match omdb {
                    Some(k) => self.omdb(imdb_id, k).await,
                    None => None,
                }
            }
        );
        // Do not negatively cache when all configured providers failed (transient outage or invalid key).
        if a.is_none() && b.is_none() {
            return Ratings::default();
        }
        let mut out = a.unwrap_or_default();
        if let Some(b) = b {
            out.fill_from(b);
        }
        if out.imdb.is_some() {
            out.links.insert("imdb", format!("https://www.imdb.com/title/{imdb_id}/"));
        }
        {
            let mut cache = self.cache.locked();
            if cache.len() >= 256 && !cache.contains_key(&key) {
                cache.retain(|_, (at, _)| at.elapsed() < TTL);
                if cache.len() >= 256 {
                    if let Some(oldest) = cache.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone()) {
                        cache.remove(&oldest);
                    }
                }
            }
            cache.insert(key, (Instant::now(), out.clone()));
        }
        out
    }

    fn mdblist_urls(&self, kind: &str, imdb_id: &str) -> (String, String) {
        #[cfg(test)]
        if let Some(b) = self.base_override.locked().clone() {
            return (format!("{b}/mdblist/imdb/{kind}/{imdb_id}"), format!("{b}/mdblist/api/"));
        }
        (format!("https://api.mdblist.com/imdb/{kind}/{imdb_id}"), "https://mdblist.com/api/".to_owned())
    }

    fn omdb_url(&self) -> String {
        #[cfg(test)]
        if let Some(b) = self.base_override.locked().clone() {
            return format!("{b}/omdb/");
        }
        "https://www.omdbapi.com/".to_owned()
    }

    /// The answer as JSON, or `None` (logged by host: the query holds the key).
    async fn json(&self, url: &str, query: &[(&str, &str)]) -> Option<Value> {
        let req = self.http.get(url).timeout(Duration::from_secs(10)).query(query);
        let res = async { req.send().await?.error_for_status()?.json().await }.await;
        res.map_err(|e| {
            let host = reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
            tracing::warn!("ratings from {host} failed: {}", e.without_url());
        })
        .ok()
    }

    async fn mdblist(&self, imdb_id: &str, ty: &str, key: &str) -> Option<Ratings> {
        let series = ty == "series";
        let kind = if series { "show" } else { "movie" };
        // The current API, then the older single endpoint (older keys).
        let (primary_url, legacy_url) = self.mdblist_urls(kind, imdb_id);
        let v = match self.json(&primary_url, &[("apikey", key)]).await {
            Some(v) if v["ratings"].is_array() => v,
            _ => self.json(&legacy_url, &[("apikey", key), ("i", imdb_id)]).await?,
        };
        let mut r = Ratings::default();
        for item in v["ratings"].as_array()? {
            let value = item["value"].as_f64().or_else(|| item["value"].as_str().and_then(|s| s.parse().ok()));
            let Some(value) = value.filter(|v| *v > 0.0) else { continue };
            let pct = || Some(value.round().clamp(0.0, 100.0) as u32);
            // The site's path for the title ("/m/heat_1995"), where MDBList knows it.
            let path = item["url"].as_str().filter(|p| p.starts_with('/'));
            let mut link = |field: &'static str, base: &str| {
                if let Some(p) = path {
                    r.links.insert(field, format!("{base}{p}"));
                }
            };
            match item["source"].as_str().unwrap_or_default() {
                "tomatoes" => {
                    link("rottenTomatoes", "https://www.rottentomatoes.com");
                    r.rotten_tomatoes = pct();
                }
                "popcorn" | "tomatoesaudience" => {
                    link("audience", "https://www.rottentomatoes.com");
                    r.audience = pct();
                }
                "metacritic" => {
                    link(
                        "metacritic",
                        if series { "https://www.metacritic.com/tv" } else { "https://www.metacritic.com/movie" },
                    );
                    r.metacritic = pct();
                }
                "letterboxd" => {
                    link("letterboxd", "https://letterboxd.com");
                    r.letterboxd = Some(value);
                }
                "trakt" => r.trakt = pct(),
                "tmdb" => r.tmdb = pct(),
                "imdb" => {
                    r.imdb = Some(value);
                    r.imdb_votes = item["votes"].as_u64().filter(|n| *n > 0);
                }
                "myanimelist" | "mal" => {
                    link("mal", "https://myanimelist.net");
                    r.mal = Some(value);
                }
                _ => {}
            }
        }
        if r.trakt.is_some() {
            r.links
                .insert("trakt", format!("https://app.trakt.tv/{}/{imdb_id}", if series { "shows" } else { "movies" }));
        }
        if let Some(id) = v["ids"]["tmdb"].as_u64().filter(|_| r.tmdb.is_some()) {
            r.links.insert("tmdb", format!("https://www.themoviedb.org/{}/{id}", if series { "tv" } else { "movie" }));
        }
        if let Some(id) = v["ids"]["mal"].as_u64().filter(|_| r.mal.is_some()) {
            r.links.entry("mal").or_insert_with(|| format!("https://myanimelist.net/anime/{id}"));
        }
        r.rated = v["certification"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        Some(r)
    }

    async fn omdb(&self, imdb_id: &str, key: &str) -> Option<Ratings> {
        let url = self.omdb_url();
        let v = self.json(&url, &[("apikey", key), ("i", imdb_id)]).await?;
        if v["Response"] == "False" {
            return None;
        }
        let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty() && *s != "N/A").map(str::to_owned);
        let mut r = Ratings {
            imdb: text("imdbRating").and_then(|s| s.parse().ok()),
            imdb_votes: text("imdbVotes").and_then(|s| s.replace(',', "").parse().ok()),
            awards: text("Awards"),
            rated: text("Rated"),
            metacritic: text("Metascore").and_then(|s| s.parse().ok()),
            ..Default::default()
        };
        for item in v["Ratings"].as_array().into_iter().flatten() {
            let value = item["Value"].as_str().unwrap_or_default();
            match item["Source"].as_str() {
                Some("Rotten Tomatoes") => r.rotten_tomatoes = value.trim_end_matches('%').parse().ok(),
                Some("Metacritic") => r.metacritic = r.metacritic.or_else(|| value.split('/').next()?.parse().ok()),
                _ => {}
            }
        }
        Some(r)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn cache_key_hashes_api_keys_and_distinguishes_changes() {
        let k1 = ratings_cache_key("tt0000001", "movie", Some("key_a"), None);
        let k2 = ratings_cache_key("tt0000001", "movie", Some("key_b"), None);
        assert_ne!(k1, k2);
        assert!(!k1.contains("key_a"));
        assert!(!k2.contains("key_b"));
    }

    #[tokio::test]
    async fn does_not_cache_when_all_configured_providers_fail() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let hits_srv = hits_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = stream.read(&mut buf).await;
                    let n = hits_srv.fetch_add(1, Ordering::SeqCst);
                    let (status, body) = if n == 0 {
                        (500, r#"{"Response":"False"}"#)
                    } else {
                        (200, r#"{"Response":"True","imdbRating":"8.4","Metascore":"81"}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let client = RatingsClient::with_client(reqwest::Client::new());
        *client.base_override.locked() = Some(base);

        // First call fails transiently (500): returns default and MUST NOT cache.
        let r1 = client.get("tt0000001", "movie", None, Some("omdb_key")).await;
        assert_eq!(r1.imdb, None);
        assert!(client.cache.locked().is_empty());

        // Second call succeeds and caches the ratings.
        let r2 = client.get("tt0000001", "movie", None, Some("omdb_key")).await;
        assert_eq!(r2.imdb, Some(8.4));
        assert_eq!(r2.metacritic, Some(81));
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        // Third call with same key hits cache (no extra HTTP request).
        let r3 = client.get("tt0000001", "movie", None, Some("omdb_key")).await;
        assert_eq!(r3.imdb, Some(8.4));
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn rejects_malformed_imdb_ids_without_network_requests() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf).await;
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await;
            }
        });

        let client = RatingsClient::with_client(reqwest::Client::new());
        *client.base_override.locked() = Some(base);

        for bad in ["tt", "tt1/../../user?extra=1", "tt12345?foo=bar", "tt12345abc", "tt12345678901234567", "nm0000001"]
        {
            let r = client.get(bad, "movie", Some("mdb_key"), Some("omdb_key")).await;
            assert!(r.imdb.is_none() && r.links.is_empty(), "expected empty ratings for {bad}");
        }
        assert_eq!(hits.load(Ordering::SeqCst), 0, "malformed imdb_id must never trigger upstream requests");
    }
}
