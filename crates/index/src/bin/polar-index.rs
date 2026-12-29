//! Standalone catalog add-on. POLAR_CATALOG_FILE selects a local snapshot
//! instead of live providers. See docs/catalog.md for deployment and schema.

#[path = "server/connections.rs"]
mod connections;
#[cfg(test)]
#[path = "server/tests.rs"]
mod tests;

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{OriginalUri, Path, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use connections::Connections;
use polar_addon::{CatalogExtra, IndexPage, Manifest, ManifestCatalog, Meta};
use polar_index::{snapshot::Snapshot, IndexConfig, IndexError, Indexer, MAX_SKIP};
use serde::Serialize;
use tower_http::{compression::CompressionLayer, cors::CorsLayer};

enum Source {
    Live(Indexer),
    Local(Box<Local>),
}

struct Local {
    data: Snapshot,
    movies: Connections,
    series: Connections,
}

struct Server {
    source: Source,
    manifest: Bytes,
}

#[derive(Serialize)]
struct Detail {
    meta: Meta,
}

fn local_manifest(data: &Snapshot) -> Manifest {
    let mut manifest = Indexer::manifest();
    manifest.description = Some("Movie and series metadata from a self-hosted Polarity catalog.".into());
    manifest.catalogs.clear();
    manifest.types.retain(|ty| data.titles().any(|m| m.preview.ty == *ty));
    for ty in &manifest.types {
        let genres: BTreeSet<_> =
            data.titles().filter(|m| m.preview.ty == *ty).flat_map(|m| &m.preview.genres).collect();
        let mut filters = vec![CatalogExtra { name: "skip".into(), options: None, is_required: false }];
        if !genres.is_empty() {
            filters.push(CatalogExtra {
                name: "genre".into(),
                options: Some(genres.into_iter().cloned().collect()),
                is_required: false,
            });
        }
        let mut add = |id: &str, name: &str, extra| {
            manifest.catalogs.push(ManifestCatalog { ty: ty.clone(), id: id.into(), name: Some(name.into()), extra });
        };
        let duration = if ty == "movie" { "100 minutes or less" } else { "30 minutes or less" };
        let special = [("short", duration), ("crossovers", "Genre crossovers"), ("timecapsule", "Across the decades")];
        for (id, name) in special.iter().chain(polar_index::CATALOGS) {
            if !data.catalog(ty, id, 0, None, None).is_empty() {
                add(id, if *id == "top_rated" { "Acclaimed" } else { name }, filters.clone());
            }
        }
        // One search per type, even in clients that query every searchable catalog.
        filters.push(CatalogExtra { name: "search".into(), options: None, is_required: true });
        add("search", "Search", filters);
        add("connections", "Connections", vec![CatalogExtra { name: "seed".into(), options: None, is_required: true }]);
    }
    manifest
}

fn app(source: Source) -> Router {
    let mut routes = Router::new();
    let manifest = match &source {
        Source::Live(_) => Indexer::manifest(),
        Source::Local(local) => {
            routes = routes
                .route("/", get(explore))
                .route(
                    "/explore.css",
                    get(async || ([(header::CONTENT_TYPE, "text/css")], include_str!("server/explore.css"))),
                )
                .route(
                    "/explore.js",
                    get(async || ([(header::CONTENT_TYPE, "text/javascript")], include_str!("server/explore.js"))),
                );
            local_manifest(&local.data)
        }
    };
    let manifest = Bytes::from(serde_json::to_vec(&manifest).expect("serialize manifest"));
    routes
        .route("/healthz", get(health))
        .route("/manifest.json", get(manifest_response))
        .route("/catalog/{ty}/{*rest}", get(catalog))
        .route("/meta/{ty}/{*rest}", get(meta))
        .layer(CompressionLayer::new())
        .layer(CorsLayer::permissive())
        .with_state(Arc::new(Server { source, manifest }))
}

impl Source {
    fn local(data: Snapshot) -> Self {
        let movies = Connections::build(&data, "movie");
        let series = Connections::build(&data, "series");
        Self::Local(Box::new(Local { data, movies, series }))
    }
}

#[tokio::main]
async fn main() -> Result<(), String> {
    tracing_subscriber::fmt().with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into())).init();
    let source = if let Some(path) = std::env::var_os("POLAR_CATALOG_FILE") {
        let data = Snapshot::load(std::path::Path::new(&path))?;
        tracing::info!(titles = data.len(), "loaded catalog snapshot");
        Source::local(data)
    } else {
        let index = Indexer::new(IndexConfig {
            tmdb_key: std::env::var("TMDB_API_KEY").ok(),
            language: std::env::var("TMDB_LANGUAGE").ok(),
            ..IndexConfig::default()
        });
        tracing::info!(source = index.source(), "live index");
        Source::Live(index)
    };
    let app = app(source);
    let bind = std::env::var("POLAR_BIND").unwrap_or_else(|_| "127.0.0.1".into());
    let port = std::env::var("PORT").unwrap_or_else(|_| "7000".into()).parse::<u16>().map_err(|_| "invalid PORT")?;
    let listener =
        tokio::net::TcpListener::bind((bind.as_str(), port)).await.map_err(|e| format!("cannot listen ({e})"))?;
    tracing::info!(port, "Polarity Index ready");
    axum::serve(listener, app).await.map_err(|e| e.to_string())
}

async fn explore() -> impl IntoResponse {
    ([
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' https://images.metahub.space https://image.tmdb.org; base-uri 'none'; frame-ancestors 'none'"),
        (header::REFERRER_POLICY, "no-referrer"),
    ], Html(include_str!("server/explore.html")))
}

async fn health(State(s): State<Arc<Server>>) -> Json<serde_json::Value> {
    Json(match &s.source {
        Source::Live(_) => serde_json::json!({"mode":"live"}),
        Source::Local(local) => serde_json::json!({"mode":"snapshot", "titles":local.data.len()}),
    })
}

async fn manifest_response(State(s): State<Arc<Server>>) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "public, max-age=3600")], s.manifest.clone())
}

// Axum's Path has already decoded %26 and %2F. Split the raw path first so
// punctuation inside a title never becomes a second argument or a path segment.
fn parse_rest(path: &str) -> Option<(String, HashMap<String, String>)> {
    let rest = path.splitn(4, '/').nth(3)?.strip_suffix(".json")?;
    let (id, extra) = rest.split_once('/').unwrap_or((rest, ""));
    let mut args = HashMap::new();
    for pair in extra.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=')?;
        let key = urlencoding::decode(key).ok()?.into_owned();
        let value = urlencoding::decode(value).ok()?.into_owned();
        if key.len() > 32 || value.len() > 256 || args.len() >= 4 || args.insert(key, value).is_some() {
            return None;
        }
    }
    Some((urlencoding::decode(id).ok()?.into_owned(), args))
}

fn cached<T: Serialize>(payload: T, policy: &'static str) -> Response {
    ([(header::CACHE_CONTROL, HeaderValue::from_static(policy))], Json(payload)).into_response()
}

const CATALOG_TTL: &str = "public, max-age=300, stale-while-revalidate=3600";
const META_TTL: &str = "public, max-age=1800, stale-while-revalidate=21600";

async fn catalog(
    State(s): State<Arc<Server>>,
    Path((ty, _)): Path<(String, String)>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    let Some((id, args)) = parse_rest(uri.path()) else { return StatusCode::BAD_REQUEST.into_response() };
    let get = |key: &str| args.get(key).map(String::as_str);
    let Ok(skip) = get("skip").unwrap_or("0").parse::<u32>() else { return StatusCode::BAD_REQUEST.into_response() };
    if skip > MAX_SKIP {
        return cached(IndexPage::default(), CATALOG_TTL);
    }
    let genre = get("genre");
    let search = get("search");
    let result = match &s.source {
        Source::Live(ix) => match search {
            Some(q) => ix.search(&ty, q).await,
            None => ix.catalog(&ty, &id, skip - skip % polar_index::PAGE_SIZE, genre).await,
        },
        Source::Local(local) => {
            let Local { data, movies, series } = &**local;
            let mut page = if id == "connections" {
                let Some(seed) = get("seed").and_then(|id| data.get(&ty, id)) else {
                    return error(IndexError::NotFound);
                };
                let links = if ty == "movie" { movies } else { series };
                links.picks(data, seed)
            } else {
                IndexPage { metas: data.catalog(&ty, &id, skip, genre, search), ..Default::default() }
            };
            for m in &page.metas {
                if let Some(runtime) = data.get(&ty, &m.id).and_then(|m| m.runtime.as_ref()) {
                    page.runtimes.insert(m.id.clone(), runtime.clone());
                }
            }
            return cached(page, CATALOG_TTL);
        }
    };
    match result {
        Ok(metas) => cached(IndexPage { metas, ..Default::default() }, CATALOG_TTL),
        Err(e) => error(e),
    }
}

async fn meta(State(s): State<Arc<Server>>, Path((ty, rest)): Path<(String, String)>) -> Response {
    let Some(id) = rest.strip_suffix(".json").filter(|id| polar_index::is_valid_imdb_id(id)) else {
        return error(IndexError::NotFound);
    };
    let result = match &s.source {
        Source::Live(ix) => ix.meta(&ty, id).await,
        Source::Local(local) => local.data.meta(&ty, id).ok_or(IndexError::NotFound),
    };
    match result {
        Ok(meta) => cached(Detail { meta }, META_TTL),
        Err(e) => error(e),
    }
}

fn error(e: IndexError) -> Response {
    let (status, message) = match e {
        IndexError::NotFound | IndexError::UnsupportedId(_) => (StatusCode::NOT_FOUND, "not found"),
        IndexError::Upstream(_) => (StatusCode::BAD_GATEWAY, "catalog unavailable"),
    };
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}
