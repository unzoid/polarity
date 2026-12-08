//! Standalone addon server: `cargo run -p polar-index --features server`
//! then install `http://127.0.0.1:7000/manifest.json` in polar or Stremio.
//!
//! Env: `PORT` (default 7000), `TMDB_API_KEY` (optional), `TMDB_LANGUAGE`.

use std::sync::{Arc, OnceLock};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use polar_addon::{Meta, MetaPreview};
use polar_index::{IndexConfig, IndexError, Indexer, PAGE_SIZE};
use serde::Serialize;
use tower_http::compression::CompressionLayer;
use tower_http::cors::CorsLayer;

static MANIFEST_JSON: OnceLock<Bytes> = OnceLock::new();

#[derive(Serialize)]
struct MetasEnvelope {
    metas: Vec<MetaPreview>,
}

#[derive(Serialize)]
struct MetaEnvelope {
    meta: Meta,
}

#[derive(Serialize)]
struct ErrorEnvelope {
    error: String,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into())).init();

    let indexer = Arc::new(Indexer::new(IndexConfig {
        tmdb_key: std::env::var("TMDB_API_KEY").ok(),
        language: std::env::var("TMDB_LANGUAGE").ok(),
        ..IndexConfig::default()
    }));
    tracing::info!(source = indexer.source(), "polar-index starting");

    // Pre-serialize `/manifest.json` once at startup.
    let _ = MANIFEST_JSON.set(Bytes::from(serde_json::to_vec(&Indexer::manifest()).expect("serialize manifest")));

    let app = Router::new()
        .route("/manifest.json", get(manifest))
        .route("/catalog/{ty}/{*rest}", get(catalog))
        .route("/meta/{ty}/{*rest}", get(meta))
        .layer(CompressionLayer::new())
        .layer(CorsLayer::permissive())
        .with_state(indexer);

    let port = std::env::var("PORT").unwrap_or_else(|_| "7000".into());
    let listener = match tokio::net::TcpListener::bind(format!("127.0.0.1:{port}")).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("can't listen on 127.0.0.1:{port}: {e} (set PORT to use another port)");
            std::process::exit(1);
        }
    };
    tracing::info!("listening on http://127.0.0.1:{port}/manifest.json");
    if let Err(e) = axum::serve(listener, app).await {
        tracing::error!("server stopped: {e}");
        std::process::exit(1);
    }
}

async fn manifest() -> Response {
    let body = MANIFEST_JSON
        .get_or_init(|| Bytes::from(serde_json::to_vec(&Indexer::manifest()).expect("serialize manifest")))
        .clone();
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=86400")),
        ],
        body,
    )
        .into_response()
}

/// `top.json` or `top/search=sandglass&skip=20.json` → (id, extras)
fn parse_rest(rest: &str) -> (String, Vec<(String, String)>) {
    let rest = rest.trim_end_matches(".json");
    let (id, extra) = rest.split_once('/').unwrap_or((rest, ""));
    let extras = if extra.is_empty() {
        Vec::new()
    } else {
        extra
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_owned(), urlencoding::decode(v).map(|v| v.into_owned()).unwrap_or_default()))
            .collect()
    };
    (urlencoding::decode(id).map(|i| i.into_owned()).unwrap_or_default(), extras)
}

async fn catalog(State(ix): State<Arc<Indexer>>, Path((ty, rest)): Path<(String, String)>) -> Response {
    let (id, extras) = parse_rest(&rest);
    let get = |k: &str| extras.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    let result = match get("search") {
        Some(q) => ix.search(&ty, q).await,
        None => {
            let skip: u32 = get("skip").and_then(|s| s.parse().ok()).unwrap_or(0);
            if skip > polar_index::MAX_SKIP {
                Ok(Vec::new())
            } else {
                ix.catalog(&ty, &id, skip - skip % PAGE_SIZE, get("genre")).await
            }
        }
    };
    match result {
        Ok(metas) => (
            [(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=300, stale-while-revalidate=3600"))],
            Json(MetasEnvelope { metas }),
        )
            .into_response(),
        Err(e) => error(e),
    }
}

async fn meta(State(ix): State<Arc<Indexer>>, Path((ty, rest)): Path<(String, String)>) -> Response {
    let (id, _) = parse_rest(&rest);
    if !polar_index::is_valid_imdb_id(&id) {
        return error(IndexError::UnsupportedId(id));
    }
    match ix.meta(&ty, &id).await {
        Ok(meta) => (
            [(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=1800, stale-while-revalidate=21600"))],
            Json(MetaEnvelope { meta }),
        )
            .into_response(),
        Err(e) => error(e),
    }
}

fn error(e: IndexError) -> Response {
    let status = match e {
        IndexError::NotFound | IndexError::UnsupportedId(_) => StatusCode::NOT_FOUND,
        IndexError::Upstream(_) => StatusCode::BAD_GATEWAY,
    };
    (status, Json(ErrorEnvelope { error: e.to_string() })).into_response()
}
