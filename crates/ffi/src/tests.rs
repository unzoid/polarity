use std::sync::atomic::{AtomicUsize, Ordering};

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

/// A core with no index: only the add-ons' answers.
fn core(name: &str) -> Arc<Core> {
    Core::open(dir(name), None).unwrap()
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
fn addons_that_answer_are_listed_and_the_rest_left_out() {
    block(async {
        let base = addon().await;
        let core = core("addons");
        let listed =
            core.set_addons(vec![format!("{base}/manifest.json"), format!("{base}/broken/manifest.json")]).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Example Films");
        assert!(listed[0].streams);
        // The search-only catalog isn't a Home row.
        assert_eq!(listed[0].rows, 2);
    });
}

#[test]
fn home_shows_addon_rows_that_have_titles() {
    block(async {
        let base = addon().await;
        let core = core("home");
        core.set_addons(vec![format!("{base}/manifest.json")]).await;
        let rows = core.home().await;
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].key, "addon/0/movie/fresh");
        assert_eq!(rows[0].title, "Fresh · Example Films");
        assert_eq!(rows[0].cards[0].name, "The Quiet Harbour");
        assert_eq!(rows[0].cards[0].release_info.as_deref(), Some("1931"));
        assert_eq!(rows[0].cards[1].poster, None);
    });
}

#[test]
fn a_title_from_an_addon_lists_episodes_in_order_specials_last() {
    block(async {
        let base = addon().await;
        let core = core("title");
        core.set_addons(vec![format!("{base}/manifest.json")]).await;
        let title = core.title("series".into(), "ex:3".into()).await.unwrap();
        assert_eq!(title.card.name, "Tidewater");
        assert_eq!(title.genres, ["Drama"]);
        let order: Vec<&str> = title.episodes.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(order, ["ex:3:1:1", "ex:3:1:2", "ex:3:0:1"]);
    });
}

#[test]
fn a_title_no_addon_describes_is_unsupported() {
    block(async {
        let core = core("unsupported");
        let err = core.title("movie".into(), "other:1".into()).await.unwrap_err();
        assert!(matches!(err, CoreError::Unsupported { .. }), "{err:?}");
    });
}

#[test]
fn sources_keep_playable_links_best_first_with_safe_headers() {
    block(async {
        let base = addon().await;
        let core = core("sources");
        core.set_addons(vec![format!("{base}/manifest.json")]).await;
        let got = core.sources("movie".into(), "tt0000001".into()).await;
        assert_eq!(got.asked, ["Example Films"]);
        assert!(got.failed.is_empty());
        // No torrent, YouTube id or local file: the TV opens http(s) links only.
        let urls: Vec<&str> = got.sources.iter().map(|s| s.url.as_str()).collect();
        assert_eq!(urls, ["https://media.example.com/film.mkv", "https://media.example.com/film-720.mkv"]);
        let best = &got.sources[0];
        assert_eq!(best.text, "Example\n1080p\nFilm 1080p");
        assert_eq!(best.headers, [Header { name: "Referer".into(), value: "https://media.example.com/".into() }]);
        assert!(!best.stream_json.contains("ytId"));
        assert_eq!(header_fields(best.headers.clone()), ["Referer: https://media.example.com/"]);
    });
}

#[test]
fn sources_nobody_serves_ask_no_one() {
    block(async {
        let base = addon().await;
        let core = core("nobody");
        core.set_addons(vec![format!("{base}/manifest.json")]).await;
        let got = core.sources("movie".into(), "other:1".into()).await;
        assert!(got.asked.is_empty() && got.sources.is_empty());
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
fn progress_is_kept_across_starts() {
    let d = dir("progress");
    let core = Core::open(d.clone(), None).unwrap();
    core.save_progress(resume("tt0000002:1:1", 600.0)).unwrap();
    core.save_progress(resume("tt0000002:1:2", 10.0)).unwrap();
    drop(core);

    let core = Core::open(d, None).unwrap();
    assert_eq!(core.storage_problem(), None);
    let cw = core.continue_watching();
    // Opening the next episode for a few seconds doesn't take the show out.
    assert_eq!(cw.len(), 1);
    assert_eq!(cw[0].video_id, "tt0000002:1:1");
    assert!(cw[0].updated_at > 0);
    assert_eq!(cw[0].stream_json, r#"{"url":"https://media.example.com/film.mkv"}"#);
    assert_eq!(core.progress_for("tt0000002".into()).len(), 2);
}

#[test]
fn a_finished_video_leaves_continue_watching() {
    let core = core("finished");
    core.save_progress(resume("tt0000002:1:1", 1490.0)).unwrap();
    assert!(core.continue_watching().is_empty());
}

#[test]
fn a_file_that_does_not_parse_is_kept_aside() {
    let d = dir("corrupt");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("polar-tv.json"), b"{\"progress\": ").unwrap();
    let core = Core::open(d.clone(), None).unwrap();
    assert!(core.continue_watching().is_empty());
    let aside = std::fs::read_dir(&d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".corrupt-"));
    assert!(aside);
}

#[test]
fn a_file_that_cannot_be_read_is_never_written_over() {
    let d = dir("unreadable");
    // A folder where the file should be: reading it fails, and not as "missing".
    std::fs::create_dir_all(d.join("polar-tv.json")).unwrap();
    let core = Core::open(d.clone(), None).unwrap();
    assert!(core.storage_problem().is_some());
    core.save_progress(resume("tt0000002:1:1", 600.0)).unwrap();
    assert!(d.join("polar-tv.json").is_dir());
    // Still kept for this run.
    assert_eq!(core.continue_watching().len(), 1);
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

    let root = dir("polar-client");
    let paths = ClientPaths {
        data_dir: root.join("data").to_string_lossy().into_owned(),
        cache_dir: root.join("cache").to_string_lossy().into_owned(),
        downloads_dir: root.join("downloads").to_string_lossy().into_owned(),
    };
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
               Email: alice@example.com\n\
               Addon: https://addon.example.com/secret-token/manifest.json\n\
               Stream: https://user:pass@media.example.com/film.mkv?api_key=TOKEN\n\
               Host: 192.168.1.42:8080 and 10.0.0.5";
    let clean = client::redact_diagnostics_text(raw, &["/Users/alice/Library/Application Support/Polarity".to_owned()]);
    assert!(!clean.contains("/Users/alice"), "leaked path: {clean}");
    assert!(!clean.contains("alice@example.com"), "leaked email: {clean}");
    assert!(!clean.contains("secret-token"), "leaked addon url: {clean}");
    assert!(!clean.contains("TOKEN"), "leaked token: {clean}");
    assert!(!clean.contains("192.168.1.42"), "leaked LAN IP: {clean}");
    assert!(!clean.contains("10.0.0.5"), "leaked 10.x IP: {clean}");
}

#[test]
fn polar_client_storage_problem_redacts_sandbox_paths() {
    let root = dir("storage-problem-redact");
    let data_dir = root.join("data");
    std::fs::create_dir_all(data_dir.join("polarity.json")).unwrap();
    let paths = ClientPaths {
        data_dir: data_dir.to_string_lossy().into_owned(),
        cache_dir: root.join("cache").to_string_lossy().into_owned(),
        downloads_dir: root.join("downloads").to_string_lossy().into_owned(),
    };
    let client = PolarClient::new(paths, None, None).unwrap();
    let problem = client.storage_problem().expect("directory polarity.json should report storage problem");
    assert!(!problem.contains(&data_dir.to_string_lossy().to_string()), "path leaked: {problem}");
    let report = client.redacted_diagnostics_report();
    assert!(!report.contains(&data_dir.to_string_lossy().to_string()), "path leaked in report: {report}");
}

#[test]
fn secrets_status_reset_settings_and_export_import_roundtrip() {
    let root = dir("secrets-export");
    let paths = ClientPaths {
        data_dir: root.join("data").to_string_lossy().into_owned(),
        cache_dir: root.join("cache").to_string_lossy().into_owned(),
        downloads_dir: root.join("downloads").to_string_lossy().into_owned(),
    };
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

    let root2 = dir("secrets-import");
    let paths2 = ClientPaths {
        data_dir: root2.join("data").to_string_lossy().into_owned(),
        cache_dir: root2.join("cache").to_string_lossy().into_owned(),
        downloads_dir: root2.join("downloads").to_string_lossy().into_owned(),
    };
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

    let root = dir("download-no-ambient-rt");
    let url = format!("http://{addr}/film.mkv");

    // Run every download FFI call on a fresh OS thread with NO Tokio runtime entered.
    let handle = std::thread::spawn(move || {
        let paths = ClientPaths {
            data_dir: root.join("data").to_string_lossy().into_owned(),
            cache_dir: root.join("cache").to_string_lossy().into_owned(),
            downloads_dir: root.join("downloads").to_string_lossy().into_owned(),
        };
        let client = PolarClient::new(paths, None, None).unwrap();
        let started = client
            .download_start(client::StartDownloadInput {
                meta_id: "tt0000100".into(),
                kind: "movie".into(),
                video_id: "tt0000100".into(),
                name: "Big Buck Bunny".into(),
                poster: None,
                background: None,
                season: None,
                episode: None,
                episode_title: None,
                quality: "1080p".into(),
                url: url.clone(),
                headers: vec![],
            })
            .expect("download_start must enter polar-ffi Tokio runtime without panicking");
        assert_eq!(started.id, "tt0000100");

        // Wait briefly for the spawned transfer on the FFI runtime to complete.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if let Some(dl) = client.download_for_video("tt0000100".into()) {
                if dl.state == client::OfflineDownloadState::Done {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        // Also exercise pause/resume/delete on a second entry from this plain OS thread.
        let _ = client
            .download_start(client::StartDownloadInput {
                meta_id: "tt0000101".into(),
                kind: "movie".into(),
                video_id: "tt0000101".into(),
                name: "Sintel".into(),
                poster: None,
                background: None,
                season: None,
                episode: None,
                episode_title: None,
                quality: "720p".into(),
                url: "https://media.example.com/film.mkv".into(),
                headers: vec![],
            })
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
    let root = dir("anime-show-info-seasons");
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
    let paths = ClientPaths {
        data_dir: root.join("data").to_string_lossy().into_owned(),
        cache_dir: cache.to_string_lossy().into_owned(),
        downloads_dir: root.join("downloads").to_string_lossy().into_owned(),
    };
    let client = PolarClient::new(paths, None, None).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let info = rt.block_on(client.anime_show_info("tt0000434".into()));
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
