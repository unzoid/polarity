//! End-to-end loopback test: one session shares a synthetic file, `Engine` fetches and serves it.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
    create_torrent, AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, Session, SessionOptions,
};
use polar_torrent::{Engine, EpisodeHint, Limits, Options, Request, Step};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn scratch(name: &str) -> std::path::PathBuf {
    let root = std::env::var_os("POLAR_TORRENT_SCRATCH")
        .map_or_else(|| Path::new(env!("CARGO_TARGET_TMPDIR")).to_path_buf(), Into::into);
    let dir = root.join(format!("polar-torrent-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

async fn sharer(root: &Path, film: &[u8]) -> (Arc<Session>, SocketAddr, String) {
    let pack = root.join("pack");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(pack.join("notes.txt"), b"made-up notes").unwrap();
    std::fs::write(pack.join("film.mkv"), film).unwrap();
    let created = create_torrent(
        &pack,
        CreateTorrentOptions { piece_length: Some(16 * 1024), ..Default::default() },
        &BlockingSpawner::new(2),
    )
    .await
    .unwrap();
    let (hash, bytes) = (created.info_hash().as_string(), created.as_bytes().unwrap());
    let session = Session::new_with_opts(
        root.join("session"),
        SessionOptions {
            dht: None,
            listen: Some(ListenerOptions { listen_addr: "127.0.0.1:0".parse().unwrap(), ..Default::default() }),
            disable_local_service_discovery: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let opts = AddTorrentOptions {
        overwrite: true,
        output_folder: Some(pack.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let handle = session.add_torrent(AddTorrent::from_bytes(bytes), Some(opts)).await.unwrap().into_handle().unwrap();
    for _ in 0..500 {
        if handle.stats().finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(handle.stats().finished);
    let addr = session.listen_addr().unwrap();
    (session, addr, hash)
}

/// Wait until the loopback sharer has no live peer connections left (meaning `librqbit`'s
/// `on_piece_completed` has already finished disconnecting the idle single peer as `NotNeeded`,
/// preventing a same-pack `update_only_files()` switch from racing a live peer into `librqbit`'s
/// 5 s `new_pieces_notify` wait or 100 ms disconnect window).
async fn wait_sharer_idle(handle: &librqbit::ManagedTorrent) {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while handle.live().is_some_and(|l| l.stats_snapshot().peer_stats.live > 0) && std::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn get(url: &str, range: Option<&str>) -> (String, Vec<u8>) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_at(rest.find('/').unwrap());
    let mut socket = TcpStream::connect(host).await.unwrap();
    let range = range.map(|r| format!("Range: {r}\r\n")).unwrap_or_default();
    socket
        .write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{range}\r\n").as_bytes())
        .await
        .unwrap();
    let mut all = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), socket.read_to_end(&mut all)).await.unwrap().unwrap();
    let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (String::from_utf8_lossy(&all[..split]).into_owned(), all[split + 4..].to_vec())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plays_a_file_from_a_peer() {
    let film: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let (root, cache) = (scratch("sharer"), scratch("cache"));
    let (_sharer, peer, hash) = sharer(&root, &film).await;

    let engine = Engine::start_with(
        cache.clone(),
        Options {
            dht: false,
            initial_peers: vec![peer],
            metadata_timeout: Duration::from_secs(20),
            disable_upload: false,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let no_share = Limits { disable_upload: false, keep_sharing: false, ..Default::default() };
    let steps = Arc::new(Mutex::new(Vec::new()));
    let log = steps.clone();
    let request = Request { info_hash: hash.clone(), file_idx: None, sources: vec![], ..Default::default() };
    let opened = engine.open(&request, no_share, Arc::new(move |s| log.lock().unwrap().push(s))).await.unwrap();

    assert_eq!(opened.size, film.len() as u64);
    assert!(
        opened.url.starts_with("http://127.0.0.1:") && opened.url.ends_with("/video.mkv") && engine.owns(&opened.url)
    );
    {
        let steps = steps.lock().unwrap();
        assert_eq!(steps[0], Step::Searching { trackers: 0, dht: false });
        assert!(
            matches!(&steps[1], Step::Metadata { files: 2, ext: Some(e), size, .. } if e == "mkv" && *size == film.len() as u64)
        );
    }

    let (head, body) = get(&opened.url, Some("bytes=200000-200999")).await;
    assert!(head.starts_with("HTTP/1.1 206") && body == film[200_000..201_000]);
    let (head, body) = get(&opened.url, None).await;
    assert!(head.starts_with("HTTP/1.1 200") && body == film);

    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !steps.lock().unwrap().iter().any(|s| matches!(s, Step::Peers { .. })) && std::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(steps.lock().unwrap().iter().any(|s| matches!(s, Step::Peers { .. })));

    engine.close(no_share).await;
    assert!(get(&opened.url, None).await.0.starts_with("HTTP/1.1 404") && !cache.join(&hash).exists());

    let err = engine.open(&request, Limits { cache_bytes: 1000, ..no_share }, Arc::new(|_| {})).await.unwrap_err();
    assert!(err.contains("larger than the torrent cache limit"), "{err}");

    let err =
        engine.open(&Request { file_idx: Some(5), ..request.clone() }, no_share, Arc::new(|_| {})).await.unwrap_err();
    assert!(err.contains("file 6 but this torrent has 2"), "{err}");

    let sharing = Limits { keep_sharing: true, ..no_share };
    let first = engine.open(&request, sharing, Arc::new(|_| {})).await.unwrap();
    engine.close(sharing).await;
    assert!(cache.join(&hash).exists());
    let again = engine.open(&request, sharing, Arc::new(|_| {})).await.unwrap();
    assert_ne!(first.url, again.url);
    assert_eq!(get(&again.url, Some("bytes=0-99")).await.1, &film[..100]);

    engine.shutdown().await;
    assert!(std::fs::read_dir(&cache).unwrap().next().is_none());
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn bad_hash_and_no_peers() {
    // Use an ephemeral local listener that accepts and closes immediately instead of a dead
    // port like `127.0.0.1:9`, avoiding Windows' ~2 s Winsock SYN retry.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent_addr = silent.local_addr().unwrap();
    let silent_task = tokio::spawn(async move {
        while let Ok((sock, _)) = silent.accept().await {
            drop(sock);
        }
    });
    let dir = scratch("lonely");
    let engine = Engine::start_with(
        dir.clone(),
        Options {
            dht: false,
            initial_peers: vec![silent_addr],
            metadata_timeout: Duration::from_millis(150),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let bad = Request { info_hash: "nope".into(), ..Default::default() };
    assert!(engine.open(&bad, Limits::default(), Arc::new(|_| {})).await.unwrap_err().contains("isn't valid"));
    let lonely = Request { info_hash: "0123456789abcdef0123456789abcdef01234567".into(), ..Default::default() };
    let err = engine.open(&lonely, Limits::default(), Arc::new(|_| {})).await.unwrap_err();
    assert!(err.contains("No peers sent") || err.contains("couldn't be opened"), "{err}");
    engine.shutdown().await;
    silent_task.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lazy_storage_kept_episode_switch_and_rapid_scrub() {
    // Keep every fixture file an exact multiple of `piece_length` (16 KiB) so Linux ext4/overlayfs
    // `read_dir` order cannot place `c_unused.mkv` adjacent to `a_ep1.mkv` across a shared piece.
    const PIECE: u32 = 16 * 1024;
    let ep1: Vec<u8> = (0..(13 * PIECE)).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let ep2: Vec<u8> = (0..(14 * PIECE)).map(|i| (i.wrapping_mul(2246822519) >> 11) as u8).collect();
    let root = scratch("pack");
    let pack = root.join("pack");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(pack.join("a_ep1.mkv"), &ep1).unwrap();
    std::fs::write(pack.join("b_ep2.mkv"), &ep2).unwrap();
    std::fs::write(pack.join("c_unused.mkv"), vec![7u8; (4 * PIECE) as usize]).unwrap();

    let created = create_torrent(
        &pack,
        CreateTorrentOptions { piece_length: Some(16 * 1024), ..Default::default() },
        &BlockingSpawner::new(2),
    )
    .await
    .unwrap();
    let hash = created.info_hash().as_string();
    let bytes = created.as_bytes().unwrap();
    let sharer_session = Session::new_with_opts(
        root.join("session"),
        SessionOptions {
            dht: None,
            listen: Some(ListenerOptions { listen_addr: "127.0.0.1:0".parse().unwrap(), ..Default::default() }),
            disable_local_service_discovery: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let handle = sharer_session
        .add_torrent(
            AddTorrent::from_bytes(bytes),
            Some(AddTorrentOptions {
                overwrite: true,
                output_folder: Some(pack.to_string_lossy().into_owned()),
                ..Default::default()
            }),
        )
        .await
        .unwrap()
        .into_handle()
        .unwrap();
    for _ in 0..500 {
        if handle.stats().finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(handle.stats().finished);
    let peer = sharer_session.listen_addr().unwrap();

    let cache = scratch("pack-cache");
    let engine = Engine::start_with(
        cache.clone(),
        Options {
            dht: false,
            initial_peers: vec![peer],
            metadata_timeout: Duration::from_secs(20),
            disable_upload: false,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let file_idx_of = |name: &str| {
        let meta = handle.metadata.load();
        meta.as_ref()
            .unwrap()
            .file_infos
            .iter()
            .position(|fi| fi.relative_filename.file_name().and_then(|n| n.to_str()) == Some(name))
            .unwrap()
    };
    let ep1_idx = file_idx_of("a_ep1.mkv");
    let ep2_idx = file_idx_of("b_ep2.mkv");

    // 1. Open ep1 with keep_sharing: lazy storage must NOT create the unselected c_unused.mkv.
    let sharing = Limits { disable_upload: false, keep_sharing: true, ..Default::default() };
    let req1 = Request { info_hash: hash.clone(), file_idx: Some(ep1_idx), sources: vec![], ..Default::default() };
    let opened1 = engine.open(&req1, sharing, Arc::new(|_| {})).await.unwrap();
    let (_, body1) = get(&opened1.url, None).await;
    assert_eq!(body1, ep1);
    assert!(!cache.join(&hash).join("c_unused.mkv").exists(), "unselected file must stay lazy");

    // 2. Close (kept), then switch to ep2 on the same kept torrent (0 ms metadata + update_only_files).
    wait_sharer_idle(&handle).await;
    engine.close(sharing).await;
    let steps = Arc::new(Mutex::new(Vec::new()));
    let log = steps.clone();
    let req2 = Request { info_hash: hash.clone(), file_idx: Some(ep2_idx), sources: vec![], ..Default::default() };
    let opened2 = engine.open(&req2, sharing, Arc::new(move |s| log.lock().unwrap().push(s))).await.unwrap();
    let expected_chosen = ep2_idx + 1;
    assert!(
        steps
            .lock()
            .unwrap()
            .iter()
            .any(|s| matches!(s, Step::Metadata { chosen, ms: 0, .. } if *chosen == expected_chosen)),
        "{:?}",
        steps.lock().unwrap()
    );

    // 3. Rapid-scrub 12 Range requests (dropping 11 sockets mid-flight) -> zero deadlock, exact bytes on 12th.
    let rest = opened2.url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_at(rest.find('/').unwrap());
    for i in 0..11u64 {
        let start = (i * 17_000) % 180_000;
        let mut sock = TcpStream::connect(host).await.unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nRange: bytes={start}-\r\n\r\n");
        let _ = sock.write_all(req.as_bytes()).await;
        drop(sock);
    }
    let (head2, body2) = get(&opened2.url, Some("bytes=100000-119999")).await;
    assert!(head2.starts_with("HTTP/1.1 206"), "{head2}");
    assert_eq!(body2, &ep2[100_000..120_000]);

    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn close_cancels_in_flight_metadata_lookup_immediately() {
    // Hold a silent peer socket open so metadata discovery stays in flight until `close()` cancels it.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent_addr = silent.local_addr().unwrap();
    let silent_task = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((sock, _)) = silent.accept().await {
            held.push(sock);
        }
    });
    let dir = scratch("cancel-list");
    let engine = Arc::new(
        Engine::start_with(
            dir.clone(),
            Options {
                dht: false,
                initial_peers: vec![silent_addr],
                metadata_timeout: Duration::from_secs(30),
                ..Default::default()
            },
        )
        .await
        .unwrap(),
    );
    let lonely = Request { info_hash: "0123456789abcdef0123456789abcdef01234567".into(), ..Default::default() };
    let e2 = engine.clone();
    let closer = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        e2.close(Limits::default()).await;
    });
    let t0 = std::time::Instant::now();
    let err = engine.open(&lonely, Limits::default(), Arc::new(|_| {})).await.unwrap_err();
    let elapsed = t0.elapsed();
    closer.await.unwrap();
    assert!(err.contains("Playback closed"), "{err}");
    assert!(elapsed < Duration::from_secs(2), "list() should abort promptly, took {elapsed:?}");

    engine.shutdown().await;
    silent_task.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Helper: build a multi-file season pack and start a seeding `Session` on loopback.
async fn season_pack_sharer(
    root: &Path,
    files: &[(&str, &[u8])],
) -> (Arc<Session>, Arc<librqbit::ManagedTorrent>, SocketAddr, String) {
    let pack = root.join("pack");
    std::fs::create_dir_all(&pack).unwrap();
    for (rel, data) in files {
        let p = pack.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&p, data).unwrap();
    }
    let created = create_torrent(
        &pack,
        CreateTorrentOptions { piece_length: Some(16 * 1024), ..Default::default() },
        &BlockingSpawner::new(2),
    )
    .await
    .unwrap();
    let hash = created.info_hash().as_string();
    let bytes = created.as_bytes().unwrap();
    let session = Session::new_with_opts(
        root.join("session"),
        SessionOptions {
            dht: None,
            listen: Some(ListenerOptions { listen_addr: "127.0.0.1:0".parse().unwrap(), ..Default::default() }),
            disable_local_service_discovery: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let handle = session
        .add_torrent(
            AddTorrent::from_bytes(bytes),
            Some(AddTorrentOptions {
                overwrite: true,
                output_folder: Some(pack.to_string_lossy().into_owned()),
                ..Default::default()
            }),
        )
        .await
        .unwrap()
        .into_handle()
        .unwrap();
    for _ in 0..500 {
        if handle.stats().finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(handle.stats().finished);
    let addr = session.listen_addr().unwrap();
    (session, handle, addr, hash)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_if_generation_and_same_pack_switch_without_keep_sharing() {
    const PIECE: u32 = 16 * 1024;
    let ep1: Vec<u8> = (0..(12 * PIECE)).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let ep2: Vec<u8> = (0..(12 * PIECE)).map(|i| (i.wrapping_mul(2246822519) >> 11) as u8).collect();
    let root = scratch("switch-noshare");
    let cache = scratch("switch-noshare-cache");
    let (_sharer, handle, peer, hash) = season_pack_sharer(&root, &[("ep1.mkv", &ep1), ("ep2.mkv", &ep2)]).await;

    let file_idx_of = |name: &str| {
        let meta = handle.metadata.load();
        meta.as_ref()
            .unwrap()
            .file_infos
            .iter()
            .position(|fi| fi.relative_filename.file_name().and_then(|n| n.to_str()) == Some(name))
            .unwrap()
    };
    let ep1_idx = file_idx_of("ep1.mkv");
    let ep2_idx = file_idx_of("ep2.mkv");

    let engine = Engine::start_with(
        cache.clone(),
        Options {
            dht: false,
            initial_peers: vec![peer],
            metadata_timeout: Duration::from_secs(20),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // 1. Single-pass cold open for ep1 (keep_sharing = false, known file_idx).
    let req1 = Request { info_hash: hash.clone(), file_idx: Some(ep1_idx), ..Default::default() };
    let opened1 = engine.open(&req1, Limits::default(), Arc::new(|_| {})).await.unwrap();
    let gen1 = engine.current_generation();
    let (_, body1) = get(&opened1.url, Some("bytes=0-16383")).await;
    assert_eq!(body1, &ep1[..16_384]);

    // 2. Switch immediately to ep2 WITHOUT keep_sharing: reuses live torrent (0 ms metadata!).
    wait_sharer_idle(&handle).await;
    let steps = Arc::new(Mutex::new(Vec::new()));
    let log = steps.clone();
    let req2 = Request { info_hash: hash.clone(), file_idx: Some(ep2_idx), ..Default::default() };
    let opened2 = engine.open(&req2, Limits::default(), Arc::new(move |s| log.lock().unwrap().push(s))).await.unwrap();
    let gen2 = engine.current_generation();
    assert!(gen2 > gen1);
    assert!(
        steps.lock().unwrap().iter().any(|s| matches!(s, Step::Metadata { ms: 0, .. })),
        "same-pack switch must reuse live torrent with 0 ms metadata: {:?}",
        steps.lock().unwrap()
    );

    // 3. Stale close_if_generation(gen1) must be ignored and leave ep2 playing!
    assert!(!engine.close_if_generation(gen1, Limits::default()).await);
    let (head2, body2) = get(&opened2.url, None).await;
    assert!(head2.starts_with("HTTP/1.1 200"), "{head2}");
    assert_eq!(body2, ep2);

    // 4. Switch back to ep1 under a tight cache_bytes cap (fits 1 episode, not 2 cumulative):
    //    must still succeed cleanly by reclaiming old pack space instead of exceeding cache_bytes.
    let tight = Limits { cache_bytes: ep1.len() as u64 + 32 * 1024, ..Default::default() };
    let opened1_again = engine.open(&req1, tight, Arc::new(|_| {})).await.unwrap();
    let gen3 = engine.current_generation();
    assert_eq!(get(&opened1_again.url, None).await.1, ep1);

    // 5. Matching close_if_generation(gen3) closes cleanly and returns 404.
    assert!(engine.close_if_generation(gen3, Limits::default()).await);
    assert!(get(&opened1_again.url, None).await.0.starts_with("HTTP/1.1 404"));

    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_same_pack_opens_never_delete_winning_episode() {
    const PIECE: u32 = 16 * 1024;
    // Keep `ep1` larger than `MAX_REQUEST_WINDOW` (48 chunks) so a mid-download `update_only_files()`
    // switch from `t2` wakes `librqbit`'s `wait_for_request_slot()` immediately instead of hitting
    // its 5 s `new_pieces_notify` wait when all pieces of a tiny file are already in flight.
    let ep1: Vec<u8> = (0..(128 * PIECE)).map(|i| (i.wrapping_mul(1103515245) >> 9) as u8).collect();
    let ep2: Vec<u8> = (0..(8 * PIECE)).map(|i| (i.wrapping_mul(214013) >> 7) as u8).collect();
    let root = scratch("concurrent-open");
    let cache = scratch("concurrent-open-cache");
    let (_sharer, handle, peer, hash) = season_pack_sharer(&root, &[("ep1.mkv", &ep1), ("ep2.mkv", &ep2)]).await;

    let file_idx_of = |name: &str| {
        let meta = handle.metadata.load();
        meta.as_ref()
            .unwrap()
            .file_infos
            .iter()
            .position(|fi| fi.relative_filename.file_name().and_then(|n| n.to_str()) == Some(name))
            .unwrap()
    };
    let ep1_idx = file_idx_of("ep1.mkv");
    let ep2_idx = file_idx_of("ep2.mkv");

    let engine = Arc::new(
        Engine::start_with(
            cache.clone(),
            Options {
                dht: false,
                initial_peers: vec![peer],
                metadata_timeout: Duration::from_secs(20),
                disable_upload: false,
                ..Default::default()
            },
        )
        .await
        .unwrap(),
    );

    for keep_sharing in [false, true] {
        let limits = Limits { disable_upload: false, keep_sharing, ..Default::default() };
        let req1 = Request { info_hash: hash.clone(), file_idx: Some(ep1_idx), ..Default::default() };
        let req2 = Request { info_hash: hash.clone(), file_idx: Some(ep2_idx), ..Default::default() };

        let e1 = engine.clone();
        let e2 = engine.clone();
        let t1 = tokio::spawn(async move { e1.open(&req1, limits, Arc::new(|_| {})).await });
        // On the cold pass (`keep_sharing = false`), give `t1` a brief head start so both tasks
        // don't collide in cold magnet resolution against a single loopback sharer; on the warm
        // pass (`meta_cache` hit), yield so `t2` genuinely races `t1` mid-open.
        if keep_sharing {
            tokio::task::yield_now().await;
        } else {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let t2 = tokio::spawn(async move { e2.open(&req2, limits, Arc::new(|_| {})).await });

        let (r1, r2) = tokio::join!(t1, t2);
        let r1 = r1.unwrap();
        let r2 = r2.unwrap();
        // Whichever call won last MUST remain live and serve exact bytes! When both succeed, either may
        // have finished last (t2 starts later but can complete first), so the live one is the winner:
        // the other was retired by the switch and answers 404.
        let (winning_url, expected) = match (r1, r2) {
            (Ok(opened1), Ok(opened2)) => {
                let (head2, _) = get(&opened2.url, None).await;
                if head2.starts_with("HTTP/1.1 200") {
                    (opened2.url, &ep2)
                } else {
                    (opened1.url, &ep1)
                }
            }
            (Err(_), Ok(opened2)) => (opened2.url, &ep2),
            (Ok(opened1), Err(_)) => (opened1.url, &ep1),
            (Err(e1), Err(e2)) => panic!("both concurrent opens failed: e1={e1}, e2={e2}"),
        };
        let (head, body) = get(&winning_url, None).await;
        assert!(head.starts_with("HTTP/1.1 200"), "keep_sharing={keep_sharing}: {head}");
        assert_eq!(&body, expected);
        engine.close(Limits { disable_upload: false, keep_sharing: false, ..Default::default() }).await;
        wait_sharer_idle(&handle).await;
    }

    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_aborts_parked_http_reader_on_undownloaded_piece() {
    const PIECE: u32 = 16 * 1024;
    let film: Vec<u8> = (0..(16 * PIECE)).map(|i| (i % 251) as u8).collect();
    let root = scratch("abort-parked");
    let cache = scratch("abort-parked-cache");
    let (sharer_session, sharer_handle, peer, hash) = season_pack_sharer(&root, &[("film.mkv", &film)]).await;

    let engine = Engine::start_with(
        cache.clone(),
        Options {
            dht: false,
            initial_peers: vec![peer],
            metadata_timeout: Duration::from_secs(20),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // First open resolves metadata and populates meta_cache, then we pause the sharer so no
    // pieces can be downloaded on the second open.
    let req = Request { info_hash: hash.clone(), file_idx: Some(0), ..Default::default() };
    let first = engine.open(&req, Limits::default(), Arc::new(|_| {})).await.unwrap();
    let _ = get(&first.url, Some("bytes=0-15")).await;
    engine.close(Limits::default()).await;

    // Remove the torrent from the sharer so pieces are unavailable and HTTP GET parks in
    // `FileStream::poll_read` (avoids `Session::stop()`'s hardcoded 1 s shutdown sleep).
    sharer_session.delete(librqbit::api::TorrentIdOrHash::Id(sharer_handle.id()), false).await.unwrap();

    let stalled = engine.open(&req, Limits::default(), Arc::new(|_| {})).await.unwrap();
    let rest = stalled.url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_at(rest.find('/').unwrap());
    let mut sock = TcpStream::connect(host).await.unwrap();
    sock.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nRange: bytes=131072-\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut hdr = [0u8; 512];
    let n = tokio::time::timeout(Duration::from_secs(5), sock.read(&mut hdr)).await.unwrap().unwrap();
    assert!(std::str::from_utf8(&hdr[..n]).unwrap().starts_with("HTTP/1.1 206"));

    // Close engine WITHOUT closing `sock`: parked FileStream must abort & client sees EOF quickly.
    let t0 = std::time::Instant::now();
    engine.close(Limits::default()).await;
    let mut buf = [0u8; 64];
    let read = tokio::time::timeout(Duration::from_millis(500), sock.read(&mut buf)).await;
    assert!(matches!(read, Ok(Ok(0))), "client must receive EOF promptly on close(), got {read:?}");
    assert!(t0.elapsed() < Duration::from_millis(500));

    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn filename_and_episode_hint_select_exact_episode_without_file_idx() {
    const PIECE: u32 = 16 * 1024;
    let ep1: Vec<u8> = (0..(4 * PIECE)).map(|i| (i % 199) as u8).collect();
    let ep2: Vec<u8> = (0..(6 * PIECE)).map(|i| (i % 211) as u8).collect();
    let sample: Vec<u8> = (0..(8 * PIECE)).map(|i| (i % 239) as u8).collect();
    let root = scratch("ep-hint");
    let cache = scratch("ep-hint-cache");
    let (_sharer, handle, peer, hash) = season_pack_sharer(
        &root,
        &[
            ("Season 2/Silver.Harbor.S02E01.mkv", &ep1),
            ("Season 2/Silver.Harbor.S02E02.mkv", &ep2),
            ("Sample/Silver.Harbor.S02E01.sample.mkv", &sample),
        ],
    )
    .await;

    let engine = Engine::start_with(
        cache.clone(),
        Options {
            dht: false,
            initial_peers: vec![peer],
            metadata_timeout: Duration::from_secs(20),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // 1. EpisodeHint S02E01 picks ep1 (4 pieces) even though ep2 (6) and sample (8) are larger!
    let req_hint = Request {
        info_hash: hash.clone(),
        file_idx: None,
        sources: vec![],
        filename: None,
        episode_hint: Some(EpisodeHint { season: Some(2), episode: Some(1), absolute: vec![] }),
    };
    let opened1 = engine.open(&req_hint, Limits::default(), Arc::new(|_| {})).await.unwrap();
    assert_eq!(opened1.size, ep1.len() as u64);
    assert_eq!(get(&opened1.url, None).await.1, ep1);

    // 2. Filename hint picks ep2 cleanly when file_idx is None.
    wait_sharer_idle(&handle).await;
    let req_name = Request {
        info_hash: hash.clone(),
        file_idx: None,
        sources: vec![],
        filename: Some("Silver.Harbor.S02E02.mkv".into()),
        episode_hint: None,
    };
    let opened2 = engine.open(&req_name, Limits::default(), Arc::new(|_| {})).await.unwrap();
    assert_eq!(opened2.size, ep2.len() as u64);
    assert_eq!(get(&opened2.url, None).await.1, ep2);

    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disabling_keep_sharing_drains_kept_torrents_and_enforces_upload_and_generation() {
    const PIECE: u32 = 16 * 1024;
    let film_a: Vec<u8> = (0..(6 * PIECE)).map(|i| (i % 251) as u8).collect();
    let film_b: Vec<u8> = (0..(6 * PIECE)).map(|i| ((i * 7 + 3) % 251) as u8).collect();
    let root_a = scratch("media6-a");
    let root_b = scratch("media6-b");
    let cache = scratch("media6-cache");
    let (_sa, ha, peer_a, hash_a) = season_pack_sharer(&root_a, &[("a.mkv", &film_a)]).await;
    let (_sb, hb, peer_b, hash_b) = season_pack_sharer(&root_b, &[("b.mkv", &film_b)]).await;

    // 1. Default Options disables upload.
    let default_cache = scratch("media6-default");
    let default_engine = Engine::start_with(
        default_cache.clone(),
        Options { dht: false, metadata_timeout: Duration::from_secs(5), ..Default::default() },
    )
    .await
    .unwrap();
    assert!(default_engine.upload_disabled());
    default_engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&default_cache);

    // 2. Upload-enabled engine keeps Torrent A on switch when keep_sharing=true, then drains
    //    state.kept when keep_sharing is turned off via close() AND via open().
    let engine = Engine::start_with(
        cache.clone(),
        Options {
            dht: false,
            initial_peers: vec![peer_a, peer_b],
            metadata_timeout: Duration::from_secs(20),
            disable_upload: false,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(!engine.upload_disabled());

    let req_a = Request { info_hash: hash_a.clone(), file_idx: Some(0), ..Default::default() };
    let req_b = Request { info_hash: hash_b.clone(), file_idx: Some(0), ..Default::default() };

    // Calling open() with disable_upload=true on an upload-enabled engine must fail closed.
    let err = engine
        .open(&req_a, Limits { disable_upload: true, keep_sharing: false, ..Default::default() }, Arc::new(|_| {}))
        .await
        .unwrap_err();
    assert!(err.contains("Upload is enabled"), "{err}");

    let sharing = Limits { disable_upload: false, keep_sharing: true, ..Default::default() };
    let no_share = Limits { disable_upload: false, keep_sharing: false, ..Default::default() };

    // Play A -> switch to B (moves A into state.kept).
    let opened_a = engine.open(&req_a, sharing, Arc::new(|_| {})).await.unwrap();
    assert_eq!(get(&opened_a.url, None).await.1, film_a);
    let opened_b = engine.open(&req_b, sharing, Arc::new(|_| {})).await.unwrap();
    assert_eq!(get(&opened_b.url, None).await.1, film_b);
    assert!(cache.join(&hash_a).exists(), "Torrent A should be kept while keep_sharing=true");
    assert!(cache.join(&hash_b).exists(), "Torrent B should be playing");

    // Disable keep_sharing and call close(): BOTH playing B and previously kept A must be removed!
    engine.close(no_share).await;
    wait_sharer_idle(&ha).await;
    wait_sharer_idle(&hb).await;
    assert!(!cache.join(&hash_a).exists(), "previously kept Torrent A must be drained on close(!keep_sharing)");
    assert!(!cache.join(&hash_b).exists(), "playing Torrent B must be removed on close(!keep_sharing)");

    // Repeat: keep A via close(sharing), then open B with keep_sharing=false -> A must be drained by open().
    let opened_a2 = engine.open(&req_a, sharing, Arc::new(|_| {})).await.unwrap();
    assert_eq!(get(&opened_a2.url, None).await.1, film_a);
    engine.close(sharing).await;
    assert!(cache.join(&hash_a).exists(), "Torrent A should stay kept after close(sharing)");

    let opened_b2 = engine.open(&req_b, no_share, Arc::new(|_| {})).await.unwrap();
    assert!(!cache.join(&hash_a).exists(), "previously kept Torrent A must be drained on open(!keep_sharing)");
    assert_eq!(get(&opened_b2.url, None).await.1, film_b);

    // 3. Stale `open_for_generation` (TAURI-11 helper) must NOT bump generation or evict active B.
    let gen_stale = engine.reserve_generation();
    let gen_live = engine.reserve_generation();
    let live_b = engine.open_for_generation(gen_live, &req_b, no_share, Arc::new(|_| {})).await.unwrap();
    assert_eq!(engine.current_generation(), gen_live);
    let stale_err = engine.open_for_generation(gen_stale, &req_a, no_share, Arc::new(|_| {})).await.unwrap_err();
    assert!(stale_err.contains("Playback closed"), "{stale_err}");
    assert_eq!(engine.current_generation(), gen_live, "stale open_for_generation must not bump generation");
    assert_eq!(get(&live_b.url, Some("bytes=0-1023")).await.1, &film_b[..1024]);

    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_dir_all(&root_a);
    let _ = std::fs::remove_dir_all(&root_b);
}
