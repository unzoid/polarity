//! End-to-end loopback test: one session shares a synthetic file, `Engine` fetches and serves it.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
    create_torrent, AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, Session, SessionOptions,
};
use polar_torrent::{Engine, Limits, Options, Request, Step};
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
    for _ in 0..100 {
        if handle.stats().finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(handle.stats().finished);
    let addr = session.listen_addr().unwrap();
    (session, addr, hash)
}

async fn get(url: &str, range: Option<&str>) -> (String, Vec<u8>) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_at(rest.find('/').unwrap());
    let mut socket = TcpStream::connect(host).await.unwrap();
    let range = range.map(|r| format!("Range: {r}\r\n")).unwrap_or_default();
    socket.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{range}\r\n").as_bytes()).await.unwrap();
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
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let steps = Arc::new(Mutex::new(Vec::new()));
    let log = steps.clone();
    let request = Request { info_hash: hash.clone(), file_idx: None, sources: vec![] };
    let opened =
        engine.open(&request, Limits::default(), Arc::new(move |s| log.lock().unwrap().push(s))).await.unwrap();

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

    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(steps.lock().unwrap().iter().any(|s| matches!(s, Step::Peers { .. })));

    engine.close(Limits::default()).await;
    assert!(get(&opened.url, None).await.0.starts_with("HTTP/1.1 404") && !cache.join(&hash).exists());

    let err =
        engine.open(&request, Limits { cache_bytes: 1000, ..Default::default() }, Arc::new(|_| {})).await.unwrap_err();
    assert!(err.contains("larger than the torrent cache limit"), "{err}");

    let err = engine
        .open(&Request { file_idx: Some(5), ..request.clone() }, Limits::default(), Arc::new(|_| {}))
        .await
        .unwrap_err();
    assert!(err.contains("file 6 but this torrent has 2"), "{err}");

    let sharing = Limits { keep_sharing: true, ..Default::default() };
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
    let dir = scratch("lonely");
    let engine = Engine::start_with(
        dir.clone(),
        Options {
            dht: false,
            initial_peers: vec!["127.0.0.1:9".parse().unwrap()],
            metadata_timeout: Duration::from_secs(1),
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
    for _ in 0..100 {
        if handle.stats().finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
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
    let sharing = Limits { keep_sharing: true, ..Default::default() };
    let req1 = Request { info_hash: hash.clone(), file_idx: Some(ep1_idx), sources: vec![] };
    let opened1 = engine.open(&req1, sharing, Arc::new(|_| {})).await.unwrap();
    let (_, body1) = get(&opened1.url, None).await;
    assert_eq!(body1, ep1);
    assert!(!cache.join(&hash).join("c_unused.mkv").exists(), "unselected file must stay lazy");

    // 2. Close (kept), then switch to ep2 on the same kept torrent (0 ms metadata + update_only_files).
    engine.close(sharing).await;
    let steps = Arc::new(Mutex::new(Vec::new()));
    let log = steps.clone();
    let req2 = Request { info_hash: hash.clone(), file_idx: Some(ep2_idx), sources: vec![] };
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
        tokio::time::sleep(Duration::from_millis(120)).await;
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
