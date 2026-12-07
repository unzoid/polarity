use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

fn block<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}

/// A fresh folder for one test's data file.
fn dir(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("polar-ffi-{}-{name}-{n}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    d
}

fn client_paths(name: &str) -> (PathBuf, ClientPaths) {
    let root = dir(name);
    let paths = ClientPaths {
        data_dir: root.join("data").to_string_lossy().into_owned(),
        cache_dir: root.join("cache").to_string_lossy().into_owned(),
        downloads_dir: root.join("downloads").to_string_lossy().into_owned(),
    };
    (root, paths)
}

fn tv_device() -> DeviceCapabilities {
    DeviceCapabilities {
        screen: 2160,
        prefer_screen: true,
        hdr: Some(true),
        dolby_vision: Some(true),
        hevc: Some(true),
        av1: Some(true),
        form: DeviceFormFactor::Tv,
    }
}

fn dl_input(id: &str, name: &str, quality: &str, url: String) -> client::StartDownloadInput {
    client::StartDownloadInput {
        meta_id: id.into(),
        kind: "movie".into(),
        video_id: id.into(),
        name: name.into(),
        poster: None,
        background: None,
        season: None,
        episode: None,
        episode_title: None,
        quality: quality.into(),
        url,
        headers: vec![],
    }
}

const MANIFEST: &str = r#"{
  "id": "org.example.films", "version": "1.0.0", "name": "Example Films",
  "resources": ["catalog", "meta", "stream"], "types": ["movie", "series"], "idPrefixes": ["tt", "ex:"],
  "catalogs": [
    {"type": "movie", "id": "fresh", "name": "Fresh"},
    {"type": "movie", "id": "find", "name": "Find", "extra": [{"name": "search", "isRequired": true}]},
    {"type": "series", "id": "empty", "name": "Nothing here"}
  ]
}"#;

const CATALOG: &str = r#"{"metas": [
  {"id": "ex:1", "type": "movie", "name": "The Quiet Harbour", "poster": "https://img.example.com/1.jpg", "releaseInfo": "1931"},
  {"id": "ex:2", "type": "movie", "name": "Lanterns at Dusk"}
]}"#;

const META: &str = r#"{"meta": {"id": "ex:3", "type": "series", "name": "Tidewater", "description": "A made-up show.",
  "genres": ["Drama"], "videos": [
    {"id": "ex:3:0:1", "title": "Special", "season": 0, "episode": 1},
    {"id": "ex:3:1:2", "title": "Second", "season": 1, "episode": 2},
    {"id": "ex:3:1:1", "title": "First", "season": 1, "episode": 1}
  ]}}"#;

const STREAMS: &str = r#"{"streams": [
  {"name": "Example\n720p", "title": "Film 720p", "url": "https://media.example.com/film-720.mkv"},
  {"name": "Example\n1080p", "title": "Film 1080p", "url": "https://media.example.com/film.mkv",
   "behaviorHints": {"proxyHeaders": {"request": {"Referer": "https://media.example.com/", "Cookie": "session=xxx"}}}},
  {"name": "Example\n2160p", "infoHash": "0000000000000000000000000000000000000000", "fileIdx": 0},
  {"name": "Trailer", "ytId": "aaaaaaaaaaa"},
  {"name": "Example\n1080p", "title": "Local file", "url": "file:///var/film.mkv"}
]}"#;

/// Serves the add-on above at `<base>/manifest.json`; `/broken/...` answers 500.
async fn addon() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let body = match path.as_str() {
                    "/manifest.json" => Some(MANIFEST),
                    "/catalog/movie/fresh.json" => Some(CATALOG),
                    "/catalog/series/empty.json" => Some(r#"{"metas": []}"#),
                    "/meta/series/ex:3.json" | "/meta/series/ex%3A3.json" => Some(META),
                    p if p.starts_with("/stream/movie/") => Some(STREAMS),
                    _ => None,
                };
                let reply = match body {
                    Some(b) => format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{b}",
                        b.len()
                    ),
                    None => "HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into(),
                };
                let _ = sock.write_all(reply.as_bytes()).await;
            });
        }
    });
    base
}

#[test]
fn polar_client_installs_addon_lists_catalogs_and_fetches_rows() {
    block(async {
        let base = addon().await;
        let (_, paths) = client_paths("addon-install");
        let client = PolarClient::new(paths, None, None).unwrap();

        let installed = client.addon_install(format!("{base}/manifest.json")).await.unwrap();
        assert_eq!(installed.name, "Example Films");
        assert!(installed.serves_streams);

        let err = client.addon_install(format!("{base}/broken/manifest.json")).await.unwrap_err();
        assert!(matches!(err, CoreError::Network { .. }), "{err:?}");

        // The search-only catalog with a required extra is excluded from browseable catalogs.
        let catalogs = client.addon_catalogs();
        assert_eq!(catalogs.len(), 2);
        assert_eq!(catalogs[0].catalog_id, "fresh");

        let cards =
            client.addon_catalog(installed.manifest_url, "movie".into(), "fresh".into(), 0, None).await.unwrap();
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].name, "The Quiet Harbour");
        assert_eq!(cards[0].release_info.as_deref(), Some("1931"));
        assert_eq!(cards[1].poster, None);
    });
}

#[test]
fn polar_client_meta_from_addon_lists_episodes_in_order_specials_last() {
    block(async {
        let base = addon().await;
        let (_, paths) = client_paths("addon-meta");
        let client = PolarClient::new(paths, None, None).unwrap();
        client.addon_install(format!("{base}/manifest.json")).await.unwrap();

        let title = client.meta("series".into(), "ex:3".into()).await.unwrap();
        assert_eq!(title.card.name, "Tidewater");
        assert_eq!(title.genres, ["Drama"]);
        let order: Vec<&str> = title.episodes.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(order, ["ex:3:1:1", "ex:3:1:2", "ex:3:0:1"]);

        let err = client.meta("movie".into(), "other:1".into()).await.unwrap_err();
        assert!(matches!(err, CoreError::Unsupported { .. }), "{err:?}");
    });
}

#[test]
fn polar_client_sources_keep_playable_links_best_first_with_safe_headers() {
    block(async {
        let base = addon().await;
        let (_, paths) = client_paths("addon-sources");
        let client = PolarClient::new(paths, None, None).unwrap();
        client.addon_install(format!("{base}/manifest.json")).await.unwrap();

        let got = client.sources("movie".into(), "tt0000001".into(), tv_device(), None, None).await;
        assert_eq!(got.asked, ["Example Films"]);
        assert!(got.failed.is_empty());
        // No torrent, YouTube id, or local file: only http(s) streams cross to Apple TV / iOS.
        let urls: Vec<&str> = got.sources.iter().map(|s| s.source.url.as_str()).collect();
        assert_eq!(urls, ["https://media.example.com/film.mkv", "https://media.example.com/film-720.mkv"]);
        let best = &got.sources[0].source;
        assert_eq!(best.text, "Example\n1080p\nFilm 1080p");
        assert_eq!(best.headers, [Header { name: "Referer".into(), value: "https://media.example.com/".into() }]);
        assert!(!best.stream_json.contains("ytId"));
        assert_eq!(header_fields(best.headers.clone()), ["Referer: https://media.example.com/"]);

        let nobody = client.sources("movie".into(), "other:1".into(), tv_device(), None, None).await;
        assert!(nobody.asked.is_empty() && nobody.sources.is_empty());
    });
}

fn resume(video: &str, position: f64) -> Resume {
    Resume {
        meta_id: "tt0000002".into(),
        video_id: video.into(),
        kind: "series".into(),
        name: "Tidewater".into(),
        poster: None,
        background: None,
        season: Some(1),
        episode: Some(1),
        episode_title: None,
        position,
        duration: 1500.0,
        stream_json: r#"{"url":"https://media.example.com/film.mkv"}"#.into(),
        updated_at: 0,
    }
}

#[test]
fn polar_client_progress_persists_across_starts_and_finishes_leave_continue_watching() {
    let (_, paths) = client_paths("progress");
    let client = PolarClient::new(paths.clone(), None, None).unwrap();
    client.save_progress(resume("tt0000002:1:1", 600.0)).unwrap();
    client.save_progress(resume("tt0000002:1:2", 10.0)).unwrap();
    client.flush().unwrap();
    drop(client);

    let reopened = PolarClient::new(paths, None, None).unwrap();
    assert_eq!(reopened.storage_problem(), None);
    let cw = reopened.continue_watching();
    // Opening the next episode for a few seconds doesn't take the show out.
    assert_eq!(cw.len(), 1);
    assert_eq!(cw[0].video_id, "tt0000002:1:1");
    assert!(cw[0].updated_at > 0);
    assert_eq!(cw[0].stream_json, r#"{"url":"https://media.example.com/film.mkv"}"#);
    assert_eq!(reopened.progress_for("tt0000002".into()).len(), 2);

    // Finishing the video removes it from Continue Watching.
    reopened.save_progress(resume("tt0000002:1:1", 1490.0)).unwrap();
    assert!(reopened.continue_watching().is_empty());
}

#[test]
fn player_options_are_the_iphones_and_fetch_nothing_by_themselves() {
    let opts = player_options();
    let get = |n: &str| opts.iter().find(|o| o.name == n).map(|o| o.value.as_str());
    assert_eq!(get("hwdec"), Some("videotoolbox-copy"));
    assert_eq!(get("ao"), Some("audiounit"));
    assert_eq!(get("ytdl"), Some("no"));
    assert_eq!(get("sub-auto"), Some("no"));
    assert_eq!(get("vo"), Some("libmpv"));
    assert_eq!(get("cache"), Some("yes"));
    assert!(opts.iter().all(|o| !o.name.starts_with('-') && !o.value.is_empty()));
}

#[test]
fn core_info_exposes_version_and_linked_crates() {
    let info = core_info();
    assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
    assert!(!info.target_os.is_empty());
    assert!(!info.target_arch.is_empty());
    assert!(info.crates.iter().any(|c| c == "polar-app"));
    assert!(info.crates.iter().any(|c| c == "polar-player"));
}

#[test]
fn polar_client_roundtrips_library_progress_vault_and_events() {
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MemKeychain(Mutex<HashMap<String, Vec<u8>>>);
    impl KeychainStore for MemKeychain {
        fn get(&self, name: String) -> Result<Option<Vec<u8>>, KeychainError> {
            Ok(self.0.lock().unwrap().get(&name).cloned())
        }
        fn set(&self, name: String, value: Vec<u8>) -> Result<(), KeychainError> {
            self.0.lock().unwrap().insert(name, value);
            Ok(())
        }
        fn delete(&self, name: String) -> Result<(), KeychainError> {
            self.0.lock().unwrap().remove(&name);
            Ok(())
        }
    }

    #[derive(Default)]
    struct Sink(Mutex<Vec<ClientEvent>>);
    impl ClientEventSink for Sink {
        fn on_event(&self, event: ClientEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    let (_, paths) = client_paths("polar-client");
    let keychain = Arc::new(MemKeychain::default());
    let sink = Arc::new(Sink::default());

    let client = PolarClient::new(paths.clone(), Some(keychain.clone()), Some(sink.clone())).unwrap();
    assert!(!client.home_shelves().is_empty());
    assert!(!client.browse_genres("movie".into()).is_empty());
    assert_eq!(client.genre_of("sci fi".into()).as_deref(), Some("Sci-Fi"));

    let saved = SavedTitle {
        id: "tt0000001".into(),
        kind: "movie".into(),
        name: "Big Buck Bunny".into(),
        poster: None,
        added_at: 1000,
    };
    assert!(client.toggle_library(saved).unwrap());
    assert!(client.in_library("tt0000001".into()));

    let movie_resume = Resume {
        meta_id: "tt0000001".into(),
        video_id: "tt0000001".into(),
        kind: "movie".into(),
        name: "Big Buck Bunny".into(),
        poster: None,
        background: None,
        season: None,
        episode: None,
        episode_title: None,
        position: 240.0,
        duration: 1500.0,
        stream_json: String::new(),
        updated_at: 0,
    };
    client.save_progress(movie_resume).unwrap();
    client.set_tmdb(Some("TOKEN".into()), Some("en-US".into())).unwrap();
    client.flush().unwrap();

    assert_eq!(client.secrets_place(), SecretsPlace::Keychain);
    let target = client.play_target_for_movie("tt0000001".into());
    assert_eq!(target.kind, UpNextKind::Resume);
    assert_eq!(target.resume_at, Some(240.0));

    let events = sink.0.lock().unwrap().clone();
    assert!(events.contains(&ClientEvent::LibraryChanged));
    assert!(events.contains(&ClientEvent::SettingsChanged));

    let reopened = PolarClient::new(paths, Some(keychain), None).unwrap();
    assert!(reopened.in_library("tt0000001".into()));
    assert_eq!(reopened.continue_watching().len(), 1);
    assert_eq!(reopened.index_source(), "TMDB");
}

#[test]
fn tune_options_maps_crates_player_presets() {
    let opts = tune_options(PlayerTune {
        dialogue_boost: true,
        volume_leveling: true,
        drc_profile: PlayerDrcProfile::LateNight,
        deband: PlayerDebandMode::On,
        hwdec: true,
        audio_channels: 2,
    });
    let get = |k: &str| opts.iter().find(|o| o.name == k).map(|o| o.value.as_str());
    assert!(get("af").unwrap_or("").contains("equalizer"));
    assert!(get("af").unwrap_or("").contains("dynaudnorm"));
    assert_eq!(get("ad-lavc-o"), Some("drc_scale=1"));
    assert_eq!(get("deband"), Some("yes"));
    assert_eq!(get("hwdec"), Some("videotoolbox-copy"));
}

#[test]
fn diagnostics_redaction_strips_paths_emails_tokens_and_lan_ips() {
    let raw = "Storage: /Users/alice/Library/Application Support/Polarity/polarity.json couldn't be read (err)\n\
               OtherPath: /Users/bob/Library/Application Support/Custom Dir/cache.db failed\n\
               Email: alice@example.com\n\
               Addon: https://addon.example.com/secret-token/manifest.json and https://addon.example.com/eyJhbGciOiJIUzI1NiJ9/stream/movie/tt1.json\n\
               Stream: https://user:pass@media.example.com/film.mkv?api_key=TOKEN\n\
               LanUrls: http://192.168.1.42:8080/x and http://169.254.169.254/latest/meta-data and http://[fd12::1]:8080/x\n\
               Host: 192.168.1.42:8080 and 10.0.0.5 and 169.254.169.254 and fd00:ec2::254 and [fd12::1]:8080";
    let clean = client::redact_diagnostics_text(raw, &["/Users/alice/Library/Application Support/Polarity".to_owned()]);
    assert!(!clean.contains("/Users/alice"), "leaked path: {clean}");
    assert!(!clean.contains("/Users/bob"), "leaked space path: {clean}");
    assert!(!clean.contains("Custom Dir"), "leaked space path tail: {clean}");
    assert!(!clean.contains("alice@example.com"), "leaked email: {clean}");
    assert!(!clean.contains("secret-token"), "leaked addon url: {clean}");
    assert!(!clean.contains("eyJhbGciOiJIUzI1NiJ9"), "leaked path-embedded token: {clean}");
    assert!(!clean.contains("TOKEN"), "leaked token: {clean}");
    assert!(!clean.contains("192.168.1.42"), "leaked LAN IP: {clean}");
    assert!(!clean.contains("10.0.0.5"), "leaked 10.x IP: {clean}");
    assert!(!clean.contains("169.254.169.254"), "leaked link-local IP: {clean}");
    assert!(!clean.contains("fd00:ec2::254"), "leaked IPv6 IMDS: {clean}");
    assert!(!clean.contains("fd12::1"), "leaked IPv6 ULA: {clean}");
}

#[test]
fn polar_client_storage_problem_redacts_sandbox_paths() {
    let (root, paths) = client_paths("storage-problem-redact");
    let data_dir = root.join("data");
    std::fs::create_dir_all(data_dir.join("polarity.json")).unwrap();
    let client = PolarClient::new(paths, None, None).unwrap();
    let problem = client.storage_problem().expect("directory polarity.json should report storage problem");
    assert!(!problem.contains(&data_dir.to_string_lossy().to_string()), "path leaked: {problem}");
    let report = client.redacted_diagnostics_report();
    assert!(!report.contains(&data_dir.to_string_lossy().to_string()), "path leaked in report: {report}");
}

#[test]
fn secrets_status_reset_settings_and_export_import_roundtrip() {
    let (_, paths) = client_paths("secrets-export");
    let client = PolarClient::new(paths, None, None).unwrap();
    assert_eq!(client.secrets_status(), ConfiguredSecretsInfo::default());

    client.set_tmdb(Some("TOKEN".into()), Some("de-DE".into())).unwrap();
    let status = client.secrets_status();
    assert!(status.has_tmdb_key);
    assert!(!status.has_omdb_key);

    // Resetting settings with keep_secrets = true preserves the TMDB key but resets language.
    client.reset_settings(true).unwrap();
    assert!(client.secrets_status().has_tmdb_key);
    let json = client.settings_json().unwrap();
    assert!(json.contains("\"en-US\""));

    // Export and import into a fresh client preserves library & playlists.
    let saved = SavedTitle {
        id: "tt0000100".into(),
        kind: "movie".into(),
        name: "Big Buck Bunny".into(),
        poster: None,
        added_at: 100,
    };
    client.toggle_library(saved).unwrap();
    let _ = client
        .playlist_create(
            "Favorites".into(),
            Some(client::PlaylistEntry {
                id: "tt0000100".into(),
                kind: "movie".into(),
                name: Some("Big Buck Bunny".into()),
                poster: None,
            }),
        )
        .unwrap();
    let exported = client.export_library_json().unwrap();

    let (_, paths2) = client_paths("secrets-import");
    let client2 = PolarClient::new(paths2, None, None).unwrap();
    let summary = client2.import_library_json(exported).unwrap();
    assert_eq!(summary.library, 1);
    assert_eq!(summary.playlists, 1);
    assert!(client2.in_library("tt0000100".into()));
    assert_eq!(client2.playlists().len(), 1);
}

#[test]
fn profile_pin_validation_helper() {
    assert!(is_valid_profile_pin("1234".into()));
    assert!(!is_valid_profile_pin("123".into()));
    assert!(!is_valid_profile_pin("abcd".into()));
}

#[test]
fn download_start_pause_resume_delete_works_from_plain_os_thread_without_tokio_runtime() {
    // Spawn a minimal std::net HTTP server so this test thread has ZERO ambient Tokio runtime.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let payload = vec![0x42u8; 4096];
    let payload_for_srv = payload.clone();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for _ in 0..4 {
            let Ok((mut stream, _)) = listener.accept() else { break };
            let mut req = [0u8; 1024];
            let _ = stream.read(&mut req);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload_for_srv.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&payload_for_srv);
        }
    });

    let (_, paths) = client_paths("download-no-ambient-rt");
    let url = format!("http://{addr}/film.mkv");

    // Run every download FFI call on a fresh OS thread with NO Tokio runtime entered.
    let handle = std::thread::spawn(move || {
        let client = PolarClient::new(paths, None, None).unwrap();
        let started = client
            .download_start(dl_input("tt0000100", "Big Buck Bunny", "1080p", url.clone()))
            .expect("download_start must enter polar-ffi Tokio runtime without panicking");
        assert_eq!(started.id, "tt0000100");

        // Wait briefly for the spawned transfer on the FFI runtime to complete.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if client
                .download_for_video("tt0000100".into())
                .is_some_and(|d| d.state == client::OfflineDownloadState::Done)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        // Also exercise pause/resume/delete on a second entry from this plain OS thread.
        let _ = client
            .download_start(dl_input("tt0000101", "Sintel", "720p", "https://media.example.com/film.mkv".into()))
            .unwrap();
        client.download_pause("tt0000101".into());
        client.download_resume("tt0000101".into());
        assert!(client.download_delete("tt0000101".into()));

        let completed = client.download_for_video("tt0000100".into()).unwrap();
        assert_eq!(completed.state, client::OfflineDownloadState::Done);
        assert_eq!(completed.received, 4096);
        assert!(client.download_delete("tt0000100".into()));
    });

    handle.join().expect("plain OS thread must complete without Tokio reactor panic");
}

#[test]
fn anime_show_info_exposes_tmdb_tvdb_seasons_and_episode_offset() {
    let (root, paths) = client_paths("anime-show-info-seasons");
    let cache = root.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(
        cache.join("anime-list-mini.json"),
        r#"[
            {"type":"TV","anilist_id":1001,"mal_id":2001,"imdb_id":["tt0000434"],"season":{"tmdb":1,"tvdb":1}},
            {"type":"TV","anilist_id":1002,"mal_id":2002,"imdb_id":["tt0000434"],"season":{"tmdb":2,"tvdb":17},"episode_offset":{"tmdb":12,"tvdb":24}}
        ]"#,
    )
    .unwrap();
    let client = PolarClient::new(paths, None, None).unwrap();
    let info = block(client.anime_show_info("tt0000434".into()));
    assert!(info.is_anime);
    assert_eq!(info.seasons.len(), 2);
    assert_eq!(info.seasons[0].season, Some(1));
    assert_eq!(info.seasons[0].tmdb_season, Some(1));
    assert_eq!(info.seasons[0].tvdb_season, Some(1));
    assert_eq!(info.seasons[0].episode_offset, None);
    assert_eq!(info.seasons[1].season, Some(2));
    assert_eq!(info.seasons[1].tmdb_season, Some(2));
    assert_eq!(info.seasons[1].tvdb_season, Some(17));
    assert_eq!(info.seasons[1].episode_offset, Some(12));
}

#[test]
fn addon_move_refresh_and_library_import_emit_events_and_preserve_disabled() {
    #[derive(Default)]
    struct CollectSink(std::sync::Mutex<Vec<ClientEvent>>);
    impl ClientEventSink for CollectSink {
        fn on_event(&self, event: ClientEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    block(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                    let body = if path.contains("/a/") {
                        r#"{"id":"org.test.a","version":"1.0.0","name":"Addon A","resources":["stream"],"types":["movie"]}"#
                    } else {
                        r#"{"id":"org.test.b","version":"1.0.0","name":"Addon B","resources":["stream"],"types":["movie"]}"#
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let (_, paths_a) = client_paths("ffi-events-a");
        let sink = Arc::new(CollectSink::default());
        let client = PolarClient::new(paths_a, None, Some(sink.clone())).unwrap();

        let url_a = format!("{base}/a/manifest.json");
        let url_b = format!("{base}/b/manifest.json");
        client.addon_install(url_a.clone()).await.unwrap();
        client.addon_install(url_b.clone()).await.unwrap();
        assert!(client.addon_set_disabled(url_a.clone(), true).unwrap());

        // addon_refresh with trailing whitespace still preserves disabled state using normalized manifest_url.
        let refreshed = client.addon_refresh(format!("  {url_a}  ")).await.unwrap();
        assert!(refreshed.disabled);
        assert!(client.addons().into_iter().find(|a| a.manifest_url == url_a).unwrap().disabled);

        // addon_move emits ClientEvent::AddonsChanged.
        sink.0.lock().unwrap().clear();
        assert!(client.addon_move(0, 1).unwrap());
        assert!(sink.0.lock().unwrap().contains(&ClientEvent::AddonsChanged));

        // Build backup JSON from client, then import into a fresh client and verify LibraryChanged + ProgressChanged.
        client
            .toggle_library(SavedTitle {
                id: "tt0000001".into(),
                kind: "movie".into(),
                name: "Big Buck Bunny".into(),
                poster: None,
                added_at: 100,
            })
            .unwrap();
        client.save_progress(resume("tt0000002:1:1", 240.0)).unwrap();
        let backup = client.export_library_json().unwrap();

        let (_, paths_b) = client_paths("ffi-events-b");
        let sink_b = Arc::new(CollectSink::default());
        let client_b = PolarClient::new(paths_b, None, Some(sink_b.clone())).unwrap();
        let summary = client_b.import_library_json(backup).unwrap();
        assert_eq!(summary.library, 1);
        assert_eq!(summary.progress, 1);
        let events = sink_b.0.lock().unwrap();
        assert!(events.contains(&ClientEvent::LibraryChanged));
        assert!(events.iter().any(|e| matches!(e, ClientEvent::ProgressChanged { .. })));
    });
}
