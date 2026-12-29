use super::*;
use polar_addon::AddonClient;
use serde_json::Value;

#[tokio::test]
async fn configured_host_is_explicit_and_never_used_by_the_live_server() {
    let http = reqwest::Client::new();
    assert!(Indexer::with_client(IndexConfig::default(), http.clone()).hosted_cache_key().is_none());
    let configured = |url: &str| Indexer::with_catalog(IndexConfig::default(), http.clone(), Some(url.to_string()));
    assert!(configured(" ").hosted_cache_key().is_none());
    assert_ne!(
        configured("http://localhost/one").hosted_cache_key(),
        configured("http://localhost/two").hosted_cache_key()
    );
    let invalid = configured("invalid");
    let err = invalid.search("movie", "Rain").await.unwrap_err();
    assert!(err.to_string().contains("POLAR_CATALOG_URL"));
}

#[test]
fn split_before_decoding_addon_extras() {
    let (id, args) = parse_rest("/catalog/movie/search/search=Wind%20%26%20Willow%2F100%2525&skip=1.json").unwrap();
    assert_eq!(id, "search");
    assert_eq!(args["search"], "Wind & Willow/100%25");
    assert_eq!(args["skip"], "1");
    assert!(parse_rest("/catalog/movie/trending/skip=0&skip=20.json").is_none());
}

#[tokio::test]
async fn snapshot_serves_the_native_client_and_explorer() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/catalog.jsonl");
    let source = Source::local(Snapshot::load(&fixture).unwrap());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, app(source)).await.unwrap() });
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let client = AddonClient::with_client(http.clone());
    let manifest = client.manifest(&format!("{base}/manifest.json")).await.unwrap();
    for ty in ["movie", "series"] {
        let catalogs: Vec<_> = manifest.catalogs.iter().filter(|c| c.ty == ty).collect();
        assert_eq!(catalogs.iter().filter(|c| c.extra("search").is_some()).count(), 1);
        assert!(catalogs.iter().any(|c| c.id == "connections" && c.extra("seed").unwrap().is_required));
        for id in ["short", "timecapsule", "crossovers"] {
            let item = catalogs.iter().find(|c| c.id == id).unwrap();
            assert!(item.extra("genre").unwrap().options.as_ref().unwrap().contains(&"Mystery".to_string()));
        }
    }

    let index = Indexer::with_catalog(IndexConfig::default(), http.clone(), Some(format!("{base}/manifest.json")));
    assert_eq!(index.source(), "Polarity Index");
    let hits = index.search("movie", "Wind & Willow").await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].name, "Wind & Willow");
    let seed = index.search("movie", "la derniere station").await.unwrap().pop().unwrap();
    assert_eq!(seed.certification.as_deref(), Some("PG"));
    let short = index.catalog("movie", "short", 0, Some("Mystery")).await.unwrap();
    assert_eq!(short.len(), 2);
    let page = index.catalog_page("movie", "short", 0, Some("Mystery")).await.unwrap();
    assert_eq!(page.runtimes[&seed.id], "96 min");
    let tail = index.catalog("movie", "short", 1, Some("Mystery")).await.unwrap();
    assert_eq!(tail.len(), 1);
    assert_eq!(tail[0].id, short[1].id);
    let episodes = index.catalog("series", "short", 0, Some("Mystery")).await.unwrap();
    let series = index.meta("series", &episodes[0].id).await.unwrap();
    assert_eq!(series.videos[1].id, format!("{}:1:2", series.preview.id));
    assert!(index.meta("series", &seed.id).await.is_err());

    let related = index.recommend("movie", &seed.id).await.unwrap();
    // Both films share the director. The additional shared genre ranks this one first.
    assert_eq!(related[0].name, "Paper Tides");
    let recommendations = index.recommendation_page("movie", &seed.id).await.unwrap();
    assert_eq!(recommendations.reasons.len(), related.len());
    assert!(related.len() >= 5);
    assert!(related.iter().all(|m| m.id != seed.id && m.ty == "movie"));
    let json = |path: String| {
        let req = http.get(format!("{base}/{path}"));
        async move { req.send().await.unwrap().error_for_status().unwrap().json::<Value>().await.unwrap() }
    };
    let picks = json(format!("catalog/movie/connections/seed={}.json", seed.id)).await;
    assert_eq!(picks["reasons"].as_object().unwrap().len(), related.len());
    let seed_meta = index.meta("movie", &seed.id).await.unwrap();
    for item in &related {
        let reason = &picks["reasons"][&item.id];
        let value = reason["value"].as_str().unwrap().to_string();
        let other = index.meta("movie", &item.id).await.unwrap();
        for m in [&seed_meta, &other] {
            assert!(match reason["kind"].as_str().unwrap() {
                "cast" => m.cast.contains(&value),
                "director" => m.director.contains(&value),
                "genre" => m.preview.genres.contains(&value),
                "studio" => m.details.studios.contains(&value),
                "year" => m.preview.release_info.as_ref() == Some(&value),
                _ => false,
            });
        }
    }
    assert_eq!(json("healthz".to_string()).await["mode"], "snapshot");
    for path in ["", "explore.css", "explore.js"] {
        let response = http.get(format!("{base}/{path}")).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!response.text().await.unwrap().is_empty());
    }
    task.abort();
}
