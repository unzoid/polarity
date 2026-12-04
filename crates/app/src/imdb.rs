//! IMDb's GraphQL API (the one imdb.com itself uses): keyless, but it answers
//! 403 without the web client's name. Here: one title's fields by IMDb id.
//! "Not known" is `None`, never an error.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::json;

const API: &str = "https://api.graphql.imdb.com/";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";

#[derive(Deserialize)]
struct Resp<T> {
    data: Option<Data<T>>,
}
#[derive(Deserialize)]
struct Data<T> {
    title: Option<T>,
}

/// `query` takes `$id: ID!` and asks for `title(id: $id) { … }`; `T` is that title.
pub async fn title<T: DeserializeOwned>(query: &str, imdb_id: &str) -> Option<T> {
    title_with(query, imdb_id, serde_json::Map::new()).await
}

/// [`title`] with more variables beside `$id` (a page's cursor).
pub async fn title_with<T: DeserializeOwned>(
    query: &str,
    imdb_id: &str,
    mut vars: serde_json::Map<String, serde_json::Value>,
) -> Option<T> {
    let valid = imdb_id.len() > 2 && imdb_id.starts_with("tt") && imdb_id[2..].bytes().all(|b| b.is_ascii_digit());
    if !valid {
        return None;
    }
    let http = polar_addon::shared_http_client();
    vars.insert("id".into(), json!(imdb_id));
    let answer = async {
        http.post(API)
            .timeout(Duration::from_secs(10))
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header("x-imdb-client-name", "imdb-web-next-localized")
            .json(&json!({ "query": query, "variables": vars }))
            .send()
            .await?
            .error_for_status()?
            .json::<Resp<T>>()
            .await
    };
    // Which title isn't logged: that would say what someone looked at.
    let resp = answer.await.map_err(|e| tracing::warn!("IMDb lookup failed: {}", e.without_url())).ok()?;
    resp.data?.title
}
