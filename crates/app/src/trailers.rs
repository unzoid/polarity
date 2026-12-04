//! Trailers as plain video files, from IMDb's GraphQL API (the one imdb.com
//! itself uses): signed MP4s up to 1080p on IMDb's CDN. "No trailer" is `None`,
//! never an error.

use serde::Serialize;
use serde_json::Value;

const QUERY: &str = "query ($id: ID!) { title(id: $id) { primaryVideos(first: 10) { edges { node {
  name { value } contentType { id } runtime { value }
  playbackURLs { displayName { value } videoMimeType url } } } } } }";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trailer {
    pub name: String,
    pub url: String,
    /// "1080p", "720p"…
    pub quality: String,
}

fn quality_rank(label: &str) -> u32 {
    match label {
        "1080p" => 4,
        "720p" => 3,
        "480p" => 2,
        "SD" => 1,
        _ => 0,
    }
}

/// A real trailer over a clip or a teaser: trailers first, then the best picture, then >= 60s.
pub async fn imdb_trailer(imdb_id: &str) -> Option<Trailer> {
    let title: Value = crate::imdb::title(QUERY, imdb_id).await?;
    title
        .pointer("/primaryVideos/edges")?
        .as_array()?
        .iter()
        .filter_map(|e| e.get("node"))
        .filter_map(|v| {
            let trailer = v.pointer("/contentType/id").and_then(Value::as_str).is_some_and(|s| s.ends_with(".trailer"));
            let long = v.pointer("/runtime/value").and_then(Value::as_u64).is_some_and(|n| n >= 60);
            let (rank, quality, url) = v
                .get("playbackURLs")?
                .as_array()?
                .iter()
                .filter(|p| p.get("videoMimeType").and_then(Value::as_str) == Some("MP4"))
                .filter_map(|p| {
                    let url = p.get("url")?.as_str()?.to_owned();
                    let q = p.pointer("/displayName/value").and_then(Value::as_str).unwrap_or("").to_owned();
                    Some((quality_rank(&q), q, url))
                })
                .max_by_key(|(r, _, _)| *r)?;
            let name = v.pointer("/name/value").and_then(Value::as_str).unwrap_or("").to_owned();
            Some(((trailer, rank, long), Trailer { name, url, quality }))
        })
        .max_by_key(|(key, _)| *key)
        .map(|(_, t)| t)
}
