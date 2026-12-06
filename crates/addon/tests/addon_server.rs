//! The add-on client against a local add-on server: each resource the app asks for, redirects,
//! HTTP errors, broken JSON and size caps, as a real add-on would answer them over HTTP.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use polar_addon::client::JSON_MAX;
use polar_addon::{
    fan_out_streams, fan_out_subtitles, AddonClient, AddonError, CircuitStateKind, FanOutConfig, HealthConfig,
    StreamFilter, StreamJob, SubtitleJob, VideoFile,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Runs a test's future (the crate's tokio has no macros; see probe.rs).
fn block<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}

const MANIFEST: &str = r#"{"id":"org.example.films","version":"1.0.0","name":"Open Films",
  "resources":["catalog","meta",{"name":"stream","types":["movie","series"],"idPrefixes":["tt"]},"subtitles"],
  "types":["movie","series"],"idPrefixes":["tt"],
  "catalogs":[{"type":"movie","id":"top","name":"Top","extra":[{"name":"search"},{"name":"skip"}]}]}"#;

/// What the server answers for a path: status, extra headers, body.
fn route(path: &str) -> (u16, Vec<(&'static str, String)>, Vec<u8>) {
    let json = |s: &str| (200, vec![("Content-Type", "application/json".into())], s.as_bytes().to_vec());
    match path {
        "/manifest.json" => json(MANIFEST),
        "/old/manifest.json" => (301, vec![("Location", "/manifest.json".into())], vec![]),
        "/loop/manifest.json" => (302, vec![("Location", "/loop/manifest.json".into())], vec![]),
        "/catalog/movie/top.json" => json(
            r#"{"metas":[{"id":"tt0001","type":"movie","name":"Sintel","poster":"https://img/p.jpg","imdbRating":"7.4"},
              {"id":"tt0002","type":"movie"},{"id":"tt0003","type":"movie","name":"Big Buck Bunny","genres":["Animation"]}]}"#,
        ),
        "/catalog/movie/top/search=tears%20of%20steel.json" => {
            json(r#"{"metas":[{"id":"tt0004","type":"movie","name":"Tears of Steel"}]}"#)
        }
        "/meta/series/tt0005.json" => json(
            r#"{"meta":{"id":"tt0005","type":"series","name":"Open Series","runtime":"24 min","videos":[
              {"id":"tt0005:1:2","title":"Two","season":1,"episode":2,"released":"2020-01-08T00:00:00.000Z"},
              {"id":"tt0005:1:1","name":"One","season":1,"number":1,"released":"2020-01-01T00:00:00.000Z","rating":"0"}]}}"#,
        ),
        "/meta/series/tt0006.json" => json(r#"{"meta":{"id":"tt0006","type":"series"}}"#),
        "/stream/series/tt0005%3A1%3A1.json" => json(
            r#"{"streams":[{"url":"https://cdn.example/one.mp4","name":"Open","title":"1080p"},
              {"externalUrl":"https://example.org/watch"},{"ytId":"abc"}]}"#,
        ),
        "/subtitles/movie/tt0001/videoSize=4512345678&filename=Film%20%282010%29.1080p.mkv.json" => json(
            r#"{"subtitles":[{"id":"1","url":"https://subs/1.srt","lang":"eng"},{"id":"2","url":"https://subs/2.srt","lang":"eng"}]}"#,
        ),
        "/subtitles/movie/tt0001.json" => json(r#"{"subtitles":[{"id":"1","url":"https://subs/1.srt","lang":"eng"}]}"#),
        "/meta/movie/broken.json" => json(r#"{"meta":"#),
        "/meta/movie/html.json" => (200, vec![("Content-Type", "text/html".into())], b"<html>busy</html>".to_vec()),
        "/catalog/movie/huge.json" => (200, vec![("Content-Length", (JSON_MAX + 1).to_string())], vec![]),
        _ if path.contains("token-") => (500, vec![], b"server error".to_vec()),
        _ => (404, vec![], b"not found".to_vec()),
    }
}

/// Serves `route` on 127.0.0.1 until the test ends; returns the base URL.
async fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, headers, body) = route(&path);
                let mut head = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n");
                if !headers.iter().any(|(k, _)| *k == "Content-Length") {
                    head += &format!("Content-Length: {}\r\n", body.len());
                }
                for (k, v) in headers {
                    head += &format!("{k}: {v}\r\n");
                }
                head += "\r\n";
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&body).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    base
}

#[test]
fn addon_client_handles_resources_redirects_errors_and_size_caps() {
    block(async {
        let base = serve().await;
        let client = AddonClient::new();

        let manifest = client.manifest(&format!("{base}/manifest.json")).await.unwrap();
        assert_eq!((manifest.name.as_str(), manifest.catalogs.len(), manifest.resources.len()), ("Open Films", 1, 4));
        assert_eq!(manifest.catalogs[0].extra.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["search", "skip"]);
        assert_eq!(client.manifest(&format!("{base}/old/manifest.json")).await.unwrap().id, "org.example.films");

        let top = client.catalog(&base, "movie", "top", &[]).await.unwrap();
        assert_eq!(top.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["tt0001", "tt0003"]);
        assert_eq!(
            (top[0].imdb_rating.as_deref(), top[1].genres.as_slice()),
            (Some("7.4"), &["Animation".to_string()][..])
        );
        let found = client
            .catalog(&format!("{base}/manifest.json"), "movie", "top", &[("search", "tears of steel")])
            .await
            .unwrap();
        assert_eq!(found[0].name, "Tears of Steel");

        let meta = client.meta(&base, "series", "tt0005").await.unwrap();
        assert_eq!(meta.preview.name, "Open Series");
        let episodes: Vec<_> =
            meta.videos.iter().map(|v| (v.id.as_str(), v.title.as_str(), v.season, v.episode)).collect();
        assert!(episodes.contains(&("tt0005:1:1", "One", 1, 1)) && episodes.contains(&("tt0005:1:2", "Two", 1, 2)));
        assert!(meta.videos.iter().all(|v| v.rating.is_none()));
        assert!(matches!(client.meta(&base, "series", "tt0006").await, Err(AddonError::Decode(_))));

        let streams = client.streams(&base, "series", "tt0005:1:1").await.unwrap();
        assert_eq!(streams.len(), 3);
        assert_eq!(
            (streams[0].url.as_deref(), streams[1].external_url.as_deref(), streams[2].yt_id.as_deref()),
            (Some("https://cdn.example/one.mp4"), Some("https://example.org/watch"), Some("abc"))
        );
        assert_eq!(client.subtitles(&base, "movie", "tt0001", &VideoFile::default()).await.unwrap().len(), 1);
        let file = VideoFile { size: Some(4_512_345_678), name: Some("Film (2010).1080p.mkv".into()) };
        assert_eq!(client.subtitles(&base, "movie", "tt0001", &file).await.unwrap().len(), 2);

        let err = client.streams(&format!("{base}/token-s3cret"), "movie", "tt0001").await.unwrap_err();
        let text = err.to_string();
        assert!(matches!(err, AddonError::Http(_)) && text.contains("500") && !text.contains("s3cret"), "{text}");
        assert!(!client
            .manifest(&format!("{base}/loop/manifest.json"))
            .await
            .unwrap_err()
            .to_string()
            .contains("/loop/"));
        assert!(client.meta(&base, "movie", "missing").await.unwrap_err().to_string().contains("404"));
        assert!(matches!(client.meta(&base, "movie", "broken").await, Err(AddonError::Decode(_))));
        assert!(matches!(client.meta(&base, "movie", "html").await, Err(AddonError::Decode(_))));
        assert!(client
            .catalog(&base, "movie", "huge", &[])
            .await
            .unwrap_err()
            .to_string()
            .contains("larger than 16 MB"));
    });
}

#[test]
fn caches_responses_revalidates_etag_304_and_coalesces_singleflight() {
    block(async {
        let hits = Arc::new(AtomicUsize::new(0));
        let etag_304s = Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits_srv = Arc::clone(&hits);
        let etag_srv = Arc::clone(&etag_304s);
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let hits_srv = Arc::clone(&hits_srv);
                let etag_srv = Arc::clone(&etag_srv);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let has_etag = req.to_ascii_lowercase().contains("if-none-match: \"v1\"");
                    hits_srv.fetch_add(1, Ordering::SeqCst);

                    if path.contains("slow-sf") || (path.contains("etag") && has_etag) {
                        tokio::time::sleep(Duration::from_millis(80)).await;
                    }
                    let reply = if path.contains("etag") && has_etag {
                        etag_srv.fetch_add(1, Ordering::SeqCst);
                        "HTTP/1.1 304 Not Modified\r\nConnection: close\r\nETag: \"v1\"\r\nCache-Control: max-age=60\r\n\r\n".to_string()
                    } else if path.contains("etag") {
                        let body = r#"{"streams":[{"url":"https://media.example.com/cached.mkv","title":"1080p"}]}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nETag: \"v1\"\r\nCache-Control: max-age=0, stale-while-revalidate=60\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    } else {
                        let body = r#"{"streams":[{"url":"https://media.example.com/sf.mkv","title":"1080p"}]}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nCache-Control: max-age=60\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    };
                    let _ = sock.write_all(reply.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        let client = AddonClient::new();
        // 1. Singleflight: 6 concurrent identical stream requests coalesce into 1 HTTP call.
        let mut futs = Vec::new();
        for _ in 0..6 {
            let c = client.clone();
            let b = base.clone();
            futs.push(async move { c.streams(&b, "movie", "slow-sf").await.unwrap() });
        }
        let results = futures::future::join_all(futs).await;
        assert!(results.iter().all(|s| s.len() == 1));
        assert_eq!(hits.load(Ordering::SeqCst), 1, "6 concurrent calls must hit server once");

        // 2. Fresh cache hit: next call serves from RAM (0 extra hits).
        let _ = client.streams(&base, "movie", "slow-sf").await.unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // 3. True SWR + ETag 304 revalidation: max-age=0, stale-while-revalidate=60 ->
        // first call caches with ETag; second call serves stale immediately (< 30 ms despite
        // 80 ms server delay) and triggers background If-None-Match -> 304 revalidation.
        let s1 = client.streams(&base, "movie", "etag").await.unwrap();
        assert_eq!(s1[0].url.as_deref(), Some("https://media.example.com/cached.mkv"));
        let t_swr = Instant::now();
        let s2 = client.streams(&base, "movie", "etag").await.unwrap();
        assert_eq!(s2[0].url.as_deref(), Some("https://media.example.com/cached.mkv"));
        assert!(t_swr.elapsed() < Duration::from_millis(40), "SWR must return immediately, took {:?}", t_swr.elapsed());
        // Wait for background revalidation to finish and confirm 304 upgraded entry back to Fresh.
        tokio::time::sleep(Duration::from_millis(160)).await;
        assert_eq!(etag_304s.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn fan_out_streams_and_subtitles_emit_progressively_and_circuit_break_dead_addon() {
    block(async {
        let fast = serve().await;
        // A dead addon that accepts and hangs forever.
        let hang_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hang_base = format!("http://{}", hang_listener.local_addr().unwrap());
        tokio::spawn(async move {
            let mut held = Vec::new();
            loop {
                let Ok((sock, _)) = hang_listener.accept().await else { return };
                held.push(sock);
            }
        });

        let client = AddonClient::with_health_config(
            polar_addon::shared_http_client(),
            HealthConfig { failure_threshold: 2, base_cooldown: Duration::from_secs(30), ..HealthConfig::default() },
        );
        let cfg = FanOutConfig { max_concurrency: 4, per_request_timeout: Duration::from_millis(120) };
        let jobs = vec![
            StreamJob {
                addon_name: "Fast".into(),
                manifest_url: format!("{fast}/manifest.json"),
                kind: "series".into(),
                video_id: "tt0005:1:1".into(),
            },
            StreamJob {
                addon_name: "Hanging".into(),
                manifest_url: format!("{hang_base}/manifest.json"),
                kind: "series".into(),
                video_id: "tt0005:1:1".into(),
            },
        ];

        // 1st call: progressive callback fires quickly for Fast BEFORE Hanging times out.
        let started = Instant::now();
        let mut first_progress_ms = None;
        let res1 = fan_out_streams(&client, &jobs, StreamFilter::default(), None, &cfg, |snap| {
            if first_progress_ms.is_none() && !snap.streams.is_empty() {
                first_progress_ms = Some(started.elapsed());
            }
        })
        .await;
        assert!(!res1.streams.is_empty());
        assert_eq!(res1.failed_addons, vec!["Hanging".to_string()]);
        assert!(first_progress_ms.unwrap() < Duration::from_millis(90), "progressive arrival must precede timeout");

        // 2nd call trips Hanging's circuit breaker (failure_threshold = 2).
        let _ = fan_out_streams(&client, &jobs, StreamFilter::default(), None, &cfg, |_| {}).await;
        assert_eq!(client.health().circuit_state(&hang_base), CircuitStateKind::Open);
        assert!(client.is_stream_circuit_open(&format!("{hang_base}/manifest.json")));

        // 3rd call: Hanging fails fast in 0 ms via open circuit instead of waiting 120ms timeout!
        let t3 = Instant::now();
        let res3 = fan_out_streams(&client, &jobs, StreamFilter::default(), None, &cfg, |_| {}).await;
        assert!(!res3.streams.is_empty());
        assert_eq!(res3.failed_addons, vec!["Hanging".to_string()]);
        assert!(t3.elapsed() < Duration::from_millis(80), "open circuit must fail fast, took {:?}", t3.elapsed());

        // `clear_cache()` clears caches AND resets open circuits.
        client.clear_cache();
        assert!(!client.is_stream_circuit_open(&format!("{hang_base}/manifest.json")));
        assert_eq!(client.health().circuit_state(&hang_base), CircuitStateKind::Closed);

        // Subtitles progressive fan-out also delivers Fast immediately while Hanging is open-circuited.
        let sub_jobs = vec![
            SubtitleJob {
                addon_name: "Fast".into(),
                manifest_url: format!("{fast}/manifest.json"),
                kind: "movie".into(),
                video_id: "tt0001".into(),
            },
            SubtitleJob {
                addon_name: "Hanging".into(),
                manifest_url: format!("{hang_base}/manifest.json"),
                kind: "movie".into(),
                video_id: "tt0001".into(),
            },
        ];
        let mut batches = 0usize;
        let sub_res = fan_out_subtitles(&client, &sub_jobs, &VideoFile::default(), &cfg, |_| {
            batches += 1;
        })
        .await;
        assert_eq!(batches, 1);
        assert_eq!(sub_res.len(), 1);
        assert_eq!(sub_res[0].addon_name, "Fast");
    });
}

#[test]
fn cancelling_half_open_probe_releases_slot_for_recovery() {
    block(async {
        let mode = Arc::new(AtomicUsize::new(0)); // 0 = 503, 1 = hang (cancelled), 2 = 200 OK
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let mode_srv = Arc::clone(&mode);
        tokio::spawn(async move {
            let mut held = Vec::new();
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let cur = mode_srv.load(Ordering::SeqCst);
                if cur == 1 {
                    held.push(sock);
                    continue;
                }
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let reply = if cur == 0 {
                        "HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_string()
                    } else {
                        let body = r#"{"streams":[{"url":"https://media.example.com/ok.mkv","title":"1080p"}]}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    };
                    let _ = sock.write_all(reply.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        let client = AddonClient::with_health_config(
            polar_addon::shared_http_client(),
            HealthConfig { failure_threshold: 2, base_cooldown: Duration::from_millis(40), ..HealthConfig::default() },
        );
        // Trip circuit open with two 503s.
        assert!(client.streams(&base, "movie", "tt0001").await.is_err());
        assert!(client.streams(&base, "movie", "tt0001").await.is_err());
        assert_eq!(client.health().circuit_state(&base), CircuitStateKind::Open);

        // Wait for cooldown, start half-open probe, and cancel it mid-flight.
        tokio::time::sleep(Duration::from_millis(55)).await;
        mode.store(1, Ordering::SeqCst);
        let cancelled = tokio::time::timeout(Duration::from_millis(30), client.streams(&base, "movie", "tt0001")).await;
        assert!(cancelled.is_err(), "probe should be cancelled by outer timeout");

        // HalfOpenGuard::drop must have released the probe slot so the next request recovers!
        mode.store(2, Ordering::SeqCst);
        let recovered = client.streams(&base, "movie", "tt0001").await.unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(client.health().circuit_state(&base), CircuitStateKind::Closed);
    });
}

#[test]
fn shared_host_broken_addon_does_not_trip_healthy_sibling_addon() {
    block(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/");
                    let reply = if path.starts_with("/broken/") {
                        "HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_string()
                    } else {
                        let body = r#"{"streams":[{"url":"https://media.example.invalid/ok.mkv","title":"1080p"}]}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    };
                    let _ = sock.write_all(reply.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        let client = AddonClient::with_health_config(
            polar_addon::shared_http_client(),
            HealthConfig { failure_threshold: 2, base_cooldown: Duration::from_secs(30), ..HealthConfig::default() },
        );
        let broken_manifest = format!("{base}/broken/manifest.json");
        let healthy_manifest = format!("{base}/healthy/manifest.json");

        assert!(client.streams(&broken_manifest, "movie", "tt0001").await.is_err());
        assert!(client.streams(&broken_manifest, "movie", "tt0001").await.is_err());
        assert_eq!(client.health().circuit_state(&broken_manifest), CircuitStateKind::Open);
        assert_eq!(client.health().circuit_state(&healthy_manifest), CircuitStateKind::Closed);

        let ok = client.streams(&healthy_manifest, "movie", "tt0001").await.unwrap();
        assert_eq!(ok.len(), 1);
    });
}

#[test]
fn l1_parsed_cache_query_string_empty_ttl_disk_swr_and_preconnect() {
    block(async {
        let stream_hits = Arc::new(AtomicUsize::new(0));
        let empty_hits = Arc::new(AtomicUsize::new(0));
        let manifest_hits = Arc::new(AtomicUsize::new(0));
        let head_hits = Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let sh = Arc::clone(&stream_hits);
        let eh = Arc::clone(&empty_hits);
        let mh = Arc::clone(&manifest_hits);
        let hh = Arc::clone(&head_hits);
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let sh = Arc::clone(&sh);
                let eh = Arc::clone(&eh);
                let mh = Arc::clone(&mh);
                let hh = Arc::clone(&hh);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let mut parts = req.split_whitespace();
                    let method = parts.next().unwrap_or("GET");
                    let path = parts.next().unwrap_or("/");
                    let reply = if method == "HEAD" {
                        hh.fetch_add(1, Ordering::SeqCst);
                        "HTTP/1.1 405 Method Not Allowed\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_string()
                    } else if path == "/manifest.json?cfg=1" {
                        mh.fetch_add(1, Ordering::SeqCst);
                        let body = r#"{"id":"test.addon","version":"1.0.0","name":"Test Addon","resources":["stream"],"types":["series"]}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nCache-Control: public, max-age=300\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    } else if path == "/stream/series/tt0009.json?cfg=1" {
                        sh.fetch_add(1, Ordering::SeqCst);
                        let body = r#"{"streams":[{"url":"https://cdn.example.invalid/s.mkv","title":"Silver.Harbor.1080p","fileIdx":"0"}],"cacheMaxAge":300,"staleRevalidate":1200}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    } else if path.contains("empty") {
                        eh.fetch_add(1, Ordering::SeqCst);
                        let body = r#"{"streams":[]}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nCache-Control: max-age=600, stale-while-revalidate=1800\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    } else {
                        "HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_string()
                    };
                    let _ = sock.write_all(reply.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("polar-addon-srv-disk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let manifest_q = format!("{base}/manifest.json?cfg=1");
        let client = AddonClient::new().with_disk_cache(dir.clone());

        // 1. Preconnect issues one HEAD per unique origin, ignores 405 without tripping health, skips within 60s.
        client.preconnect_addons(&[manifest_q.clone(), format!("{base}/other/manifest.json")]).await;
        assert_eq!(head_hits.load(Ordering::SeqCst), 1);
        assert!(!client.is_stream_circuit_open(&manifest_q));
        client.preconnect_addons(std::slice::from_ref(&manifest_q)).await;
        assert_eq!(head_hits.load(Ordering::SeqCst), 1, "preconnect must skip origins contacted within 60s");

        // 2. Query-string manifest URL hits `/stream/series/tt0009.json?cfg=1` and populates L1 parsed cache.
        let first =
            client.streams_with_options(&manifest_q, "series", "tt0009", Duration::from_secs(5), false).await.unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].file_idx, Some(0));
        assert_eq!(stream_hits.load(Ordering::SeqCst), 1);

        // L1 parsed cache hit returns the exact same Arc<[Stream]> with 0 network calls.
        let cached = client.try_cached_streams(&manifest_q, "series", "tt0009").expect("L1 cache hit");
        assert!(Arc::ptr_eq(&first, &cached));
        let second =
            client.streams_with_options(&manifest_q, "series", "tt0009", Duration::from_secs(5), false).await.unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(stream_hits.load(Ordering::SeqCst), 1);

        // `bypass_cache = true` forces a fresh network fetch.
        let refreshed =
            client.streams_with_options(&manifest_q, "series", "tt0009", Duration::from_secs(5), true).await.unwrap();
        assert_eq!(refreshed.len(), 1);
        assert_eq!(stream_hits.load(Ordering::SeqCst), 2);

        // 3. Stream payloads stay strictly in RAM (never persisted in plaintext on disk).
        let empty = client.streams_with_options(&base, "movie", "empty", Duration::from_secs(5), false).await.unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty_hits.load(Ordering::SeqCst), 1);

        tokio::time::sleep(Duration::from_millis(80)).await;
        let stream_disk_files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert!(stream_disk_files.is_empty(), "stream payloads must never be persisted in plaintext on disk");

        // 4. Public non-private manifest IS persisted to salted-hash disk SWR and serves cold restarts with 0 HTTP hits.
        let m = client.manifest(&manifest_q).await.unwrap();
        assert_eq!(m.id, "test.addon");
        assert_eq!(manifest_hits.load(Ordering::SeqCst), 1);

        tokio::time::sleep(Duration::from_millis(80)).await;
        let disk_files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(disk_files.len(), 1, "public manifest should be persisted on disk");

        let cold_client = AddonClient::new().with_disk_cache(dir.clone());
        let from_disk = cold_client.manifest(&manifest_q).await.unwrap();
        assert_eq!(from_disk.id, "test.addon");
        assert_eq!(manifest_hits.load(Ordering::SeqCst), 1);

        cold_client.clear_cache();
        let _ = std::fs::remove_dir_all(&dir);
    });
}
