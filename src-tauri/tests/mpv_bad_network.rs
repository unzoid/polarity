//! Real headless `mpv` bad-connection integration tests using synthetic `ffmpeg`-generated media
//! served over a local fault-injecting HTTP/1.1 origin (`127.0.0.1:0`, zero external URLs).
//!
//! Extracts Polarity's actual network/reconnect/cache flags directly from
//! `src-tauri/src/player/mod.rs` so regressions in mpv configuration fail these tests immediately.

#![cfg(unix)]

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, UnixStream};

const PLAYER_MOD_SRC: &str = include_str!("../src/player/mod.rs");

/// Extract Polarity's actual mpv network/reconnect/cache/keep-open flags from `BASE_MPV_ARGS`
/// (plus `--curl-enabled=no` when present in `player/mod.rs`).
fn polarity_mpv_network_args() -> Vec<String> {
    let prefixes = [
        "--keep-open=",
        "--cache=",
        "--cache-pause-initial=",
        "--demuxer-max-back-bytes=",
        "--demuxer-seekable-cache=",
        "--demuxer-lavf-analyzeduration=",
        "--demuxer-lavf-probesize=",
        "--stream-lavf-o=",
        "--stream-lavf-o-append=",
        "--demuxer-lavf-o=",
        "--demuxer-lavf-o-append=",
        "--network-timeout=",
        "--curl-enabled=",
    ];
    let base_start = PLAYER_MOD_SRC.find("const BASE_MPV_ARGS").expect("BASE_MPV_ARGS in player/mod.rs");
    let base_end = PLAYER_MOD_SRC[base_start..].find("];").expect("end of BASE_MPV_ARGS") + base_start;
    let base_block = &PLAYER_MOD_SRC[base_start..base_end];

    let mut args = Vec::new();
    let mut rest = base_block;
    while let Some(start) = rest.find("\"--") {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else { break };
        let lit = &after[..end];
        if prefixes.iter().any(|p| lit.starts_with(p)) && !args.iter().any(|existing| existing == lit) {
            args.push(lit.to_owned());
        }
        rest = &after[end + 1..];
    }
    if PLAYER_MOD_SRC.contains("\"--curl-enabled=no\"") && !args.iter().any(|a| a == "--curl-enabled=no") {
        args.push("--curl-enabled=no".to_owned());
    }
    args
}

struct SyntheticFixtures {
    _dir: PathBuf,
    mkv: Vec<u8>,
    mp4: Vec<u8>,
    hls_dir: PathBuf,
}

fn have_tool(bin: &str, flag: &str) -> bool {
    Command::new(bin).arg(flag).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

fn fixtures() -> Option<&'static SyntheticFixtures> {
    static FIXTURES: OnceLock<Option<SyntheticFixtures>> = OnceLock::new();
    FIXTURES
        .get_or_init(|| {
            if !have_tool("mpv", "--version") || !have_tool("ffmpeg", "-version") {
                return None;
            }
            let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("polar-mpv-badnet-fixtures-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).ok()?;

            let mkv_path = dir.join("clip.mkv");
            let mp4_path = dir.join("clip.mp4");
            let hls_dir = dir.join("hls");
            std::fs::create_dir_all(&hls_dir).ok()?;

            // 10s synthetic testsrc2 + silent audio at ~400 kbps (small, fast, multi-GOP for seeking/buffering).
            let gen = |args: &[&str]| -> bool {
                Command::new("ffmpeg")
                    .args(["-hide_banner", "-loglevel", "error", "-y"])
                    .args(args)
                    .status()
                    .is_ok_and(|s| s.success())
            };

            let src = [
                "-f",
                "lavfi",
                "-i",
                "testsrc2=duration=10:size=480x270:rate=24",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=48000:cl=stereo",
                "-t",
                "10",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-b:v",
                "450k",
                "-maxrate",
                "500k",
                "-bufsize",
                "500k",
                "-g",
                "24",
                "-keyint_min",
                "24",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "64k",
            ];

            let mut mkv_args = src.to_vec();
            let mkv_str = mkv_path.to_string_lossy().into_owned();
            mkv_args.push(&mkv_str);
            if !gen(&mkv_args) {
                return None;
            }

            let mp4_str = mp4_path.to_string_lossy().into_owned();
            if !gen(&["-i", &mkv_str, "-c", "copy", "-movflags", "+faststart", &mp4_str]) {
                return None;
            }

            let m3u8_path = hls_dir.join("media.m3u8");
            let seg_pattern = hls_dir.join("seg_%03d.ts");
            let m3u8_str = m3u8_path.to_string_lossy().into_owned();
            let seg_str = seg_pattern.to_string_lossy().into_owned();
            if !gen(&[
                "-i",
                &mkv_str,
                "-c",
                "copy",
                "-f",
                "hls",
                "-hls_time",
                "2",
                "-hls_playlist_type",
                "vod",
                "-hls_segment_filename",
                &seg_str,
                &m3u8_str,
            ]) {
                return None;
            }

            let mkv = std::fs::read(&mkv_path).ok()?;
            let mp4 = std::fs::read(&mp4_path).ok()?;
            Some(SyntheticFixtures { _dir: dir, mkv, mp4, hls_dir })
        })
        .as_ref()
}

fn parse_range(req: &str, total: usize) -> (usize, usize, bool) {
    for line in req.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("range: bytes=") {
            let mut parts = rest.trim().splitn(2, '-');
            let start = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0).min(total);
            let end = parts
                .next()
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse::<usize>().ok())
                .map(|e| (e + 1).min(total))
                .unwrap_or(total);
            return (start, end.max(start), true);
        }
    }
    (0, total, false)
}

#[derive(Debug, Default)]
struct PlaybackTrace {
    duration: f64,
    max_time_pos: f64,
    eof_reached_at: Option<f64>,
    saw_buffering: bool,
    end_file_errors: Vec<String>,
    events: Vec<String>,
}

struct ChildGuard {
    child: Child,
    sock_path: PathBuf,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.sock_path);
    }
}

async fn run_mpv_playback(url: &str, name: &str, speed: f64, timeout: Duration) -> PlaybackTrace {
    static NEXT_SOCK: AtomicUsize = AtomicUsize::new(0);
    let idx = NEXT_SOCK.fetch_add(1, Ordering::Relaxed);
    let sock_path = std::env::temp_dir().join(format!("polar-mpv-badnet-{}-{idx}-{name}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock_path);

    let net_args = polarity_mpv_network_args();
    assert!(!net_args.is_empty(), "failed to extract mpv network args from src-tauri/src/player/mod.rs");

    let mut cmd = Command::new("mpv");
    cmd.args([
        "--config=no",
        "--idle=yes",
        "--terminal=no",
        "--vo=null",
        "--ao=null",
        "--hwdec=no",
        "--ytdl=no",
        "--sub-auto=no",
        "--audio-file-auto=no",
        "--demuxer-max-bytes=4MiB",
        "--demuxer-readahead-secs=2",
        &format!("--speed={speed}"),
        &format!("--input-ipc-server={}", sock_path.display()),
    ])
    .args(&net_args)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());

    let child = cmd.spawn().expect("spawn mpv");
    let _guard = ChildGuard { child, sock_path: sock_path.clone() };

    let deadline = Instant::now() + Duration::from_secs(5);
    let stream = loop {
        match UnixStream::connect(&sock_path).await {
            Ok(s) => break s,
            Err(_) if Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(25)).await,
            Err(e) => panic!("failed to connect to mpv IPC socket: {e}"),
        }
    };

    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let setup_cmds = [
        json!({"command": ["observe_property", 1, "eof-reached"]}),
        json!({"command": ["observe_property", 2, "paused-for-cache"]}),
        json!({"command": ["observe_property", 3, "time-pos"]}),
        json!({"command": ["observe_property", 4, "duration"]}),
        json!({"command": ["loadfile", url, "replace"]}),
    ];
    for c in setup_cmds {
        let mut line = serde_json::to_string(&c).unwrap();
        line.push('\n');
        write_half.write_all(line.as_bytes()).await.unwrap();
    }

    let mut trace = PlaybackTrace::default();
    let mut raw = Vec::new();
    let end_at = Instant::now() + timeout;

    while Instant::now() < end_at {
        raw.clear();
        let rem = end_at.saturating_duration_since(Instant::now());
        match tokio::time::timeout(rem, reader.read_until(b'\n', &mut raw)).await {
            Ok(Ok(0)) | Err(_) => break,
            Ok(Err(_)) => break,
            Ok(Ok(_)) => {}
        }
        let line = String::from_utf8_lossy(&raw);
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };

        match msg.get("event").and_then(Value::as_str) {
            Some("property-change") => {
                let prop = msg.get("name").and_then(Value::as_str).unwrap_or_default();
                match prop {
                    "duration" => {
                        if let Some(d) = msg.get("data").and_then(Value::as_f64) {
                            if d > trace.duration {
                                trace.duration = d;
                            }
                        }
                    }
                    "time-pos" => {
                        if let Some(t) = msg.get("data").and_then(Value::as_f64) {
                            if t > trace.max_time_pos {
                                trace.max_time_pos = t;
                            }
                        }
                    }
                    "paused-for-cache" => {
                        if msg.get("data").and_then(Value::as_bool) == Some(true) {
                            trace.saw_buffering = true;
                            trace.events.push("paused-for-cache:true".into());
                        }
                    }
                    "eof-reached" if msg.get("data").and_then(Value::as_bool) == Some(true) => {
                        trace.eof_reached_at = Some(trace.max_time_pos);
                        trace.events.push(format!("eof-reached@{:.2}s/{:.2}s", trace.max_time_pos, trace.duration));
                        break;
                    }
                    _ => {}
                }
            }
            Some("end-file") => {
                let reason = msg.get("reason").and_then(Value::as_str).unwrap_or("unknown");
                trace.events.push(format!("end-file:{reason}"));
                if reason == "error" {
                    let fe = msg.get("file_error").and_then(Value::as_str).unwrap_or("unknown").to_owned();
                    trace.end_file_errors.push(fe);
                    break;
                }
            }
            Some(ev) if matches!(ev, "file-loaded" | "playback-restart") => {
                trace.events.push(ev.to_owned());
            }
            _ => {}
        }
    }

    let _ = write_half.write_all(b"{\"command\":[\"quit\"]}\n").await;
    trace
}

#[test]
fn polarity_mpv_config_disables_stream_curl_and_configures_lavf_http_reconnect() {
    let args = polarity_mpv_network_args();
    let joined = args.join("\n");
    assert!(
        args.iter().any(|a| a == "--curl-enabled=no"),
        "expected --curl-enabled=no in player/mod.rs so mpv 0.42+ uses backoff-capable stream_lavf:\n{joined}"
    );
    assert!(
        args.iter().any(|a| (a.starts_with("--stream-lavf-o=") || a.starts_with("--stream-lavf-o-append="))
            && a.contains("reconnect_on_http_error=")
            && a.contains("503")
            && a.contains("429")),
        "expected --stream-lavf-o* with reconnect_on_http_error including 429/503:\n{joined}"
    );
    assert!(
        args.iter().any(|a| (a.starts_with("--demuxer-lavf-o=") || a.starts_with("--demuxer-lavf-o-append="))
            && a.contains("reconnect_on_http_error=")),
        "expected --demuxer-lavf-o* with reconnect_on_http_error for HLS child segments:\n{joined}"
    );
    assert!(args.iter().any(|a| a == "--network-timeout=30"), "expected --network-timeout=30:\n{joined}");
    assert!(
        !args.iter().any(|a| a.contains("reconnect_delay_max=2")),
        "reconnect_delay_max=2 gives up after ~2s; must be raised:\n{joined}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mpv_survives_mid_stream_tcp_outage_on_mkv_and_mp4_without_premature_eof() {
    let Some(fx) = fixtures() else {
        eprintln!("skipping mpv_bad_network test: mpv or ffmpeg not found on PATH");
        return;
    };

    for (label, content_type, data, inject_503_during_outage) in
        [("mkv", "video/x-matroska", fx.mkv.clone(), false), ("mp4", "video/mp4", fx.mp4.clone(), true)]
    {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload = Arc::new(data);
        let outage_until: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
        let triggered = Arc::new(AtomicBool::new(false));
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();

        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let payload = payload.clone();
                let outage_until = outage_until.clone();
                let triggered = triggered.clone();
                let hits = hits_clone.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    hits.fetch_add(1, Ordering::SeqCst);

                    // During the 2.5s outage window, either return 503 or close socket immediately.
                    let in_outage = outage_until.lock().unwrap().is_some_and(|until| Instant::now() < until);
                    if in_outage {
                        if inject_503_during_outage {
                            let _ = sock
                                .write_all(
                                    b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                )
                                .await;
                        }
                        let _ = sock.shutdown().await;
                        return;
                    }

                    let (start, end, is_range) = parse_range(&req, payload.len());
                    let slice = &payload[start..end];
                    let head = if is_range {
                        format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                            slice.len(),
                            end.saturating_sub(1),
                            payload.len()
                        )
                    } else {
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            slice.len()
                        )
                    };
                    if sock.write_all(head.as_bytes()).await.is_err() {
                        return;
                    }

                    // Once the player starts reading the main body (slice > 25% of file), sever at ~30% and hold a 2.5s outage.
                    if slice.len() > payload.len() / 2 && !triggered.swap(true, Ordering::SeqCst) {
                        let cut = (payload.len() * 3) / 10;
                        let _ = sock.write_all(&slice[..cut.min(slice.len())]).await;
                        let _ = sock.flush().await;
                        *outage_until.lock().unwrap() = Some(Instant::now() + Duration::from_millis(2500));
                        #[allow(deprecated)]
                        let _ = sock.set_linger(Some(Duration::ZERO));
                        drop(sock);
                        return;
                    }

                    let _ = sock.write_all(slice).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        let url = format!("http://{addr}/clip.{label}");
        let trace = run_mpv_playback(&url, label, 2.5, Duration::from_secs(25)).await;
        server.abort();

        assert!(trace.end_file_errors.is_empty(), "{label}: unexpected end-file error: {trace:?}");
        assert!(trace.duration >= 9.0, "{label}: expected ~10s duration, got {trace:?}");
        assert!(
            trace.eof_reached_at.is_some_and(|at| at >= trace.duration - 1.5),
            "{label}: premature EOF! eof at {:?} / {:.2}s (hits={}, events={:?})",
            trace.eof_reached_at,
            trace.duration,
            hits.load(Ordering::SeqCst),
            trace.events
        );
        assert!(hits.load(Ordering::SeqCst) >= 3, "{label}: expected reconnect attempts across outage");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mpv_survives_transient_503_on_hls_segment_without_skipping_to_eof() {
    let Some(fx) = fixtures() else {
        eprintln!("skipping mpv HLS test: mpv or ffmpeg not found on PATH");
        return;
    };

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hls_dir = fx.hls_dir.clone();
    let seg2_outage_until: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    let seg2_hits = Arc::new(AtomicUsize::new(0));
    let seg2_hits_clone = seg2_hits.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let hls_dir = hls_dir.clone();
            let seg2_outage_until = seg2_outage_until.clone();
            let seg2_hits = seg2_hits_clone.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = match sock.read(&mut buf).await {
                    Ok(n) if n > 0 => n,
                    _ => return,
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let raw_path = req.split_whitespace().nth(1).unwrap_or("/");
                let name = raw_path.trim_start_matches('/');
                if name.contains("..") || name.contains('/') {
                    let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                    return;
                }

                // Inject a 2.0s 503 outage on segment 2 (`seg_002.ts`).
                if name == "seg_002.ts" {
                    let hit = seg2_hits.fetch_add(1, Ordering::SeqCst);
                    let blocked = {
                        let mut guard = seg2_outage_until.lock().unwrap();
                        if hit == 0 {
                            *guard = Some(Instant::now() + Duration::from_secs(2));
                        }
                        guard.is_some_and(|u| Instant::now() < u)
                    };
                    if blocked {
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                        let _ = sock.shutdown().await;
                        return;
                    }
                }

                let Ok(bytes) = std::fs::read(hls_dir.join(name)) else {
                    let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                    return;
                };
                let ct = if name.ends_with(".m3u8") { "application/vnd.apple.mpegurl" } else { "video/mp2t" };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                    bytes.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&bytes).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let url = format!("http://{addr}/media.m3u8");
    let trace = run_mpv_playback(&url, "hls", 2.5, Duration::from_secs(25)).await;
    server.abort();

    assert!(trace.end_file_errors.is_empty(), "hls: unexpected end-file error: {trace:?}");
    assert!(trace.duration >= 9.0, "hls: expected ~10s duration, got {trace:?}");
    assert!(
        trace.eof_reached_at.is_some_and(|at| at >= trace.duration - 2.0),
        "hls: premature EOF after segment 503 outage! trace={trace:?} seg2_hits={}",
        seg2_hits.load(Ordering::SeqCst)
    );
    assert!(seg2_hits.load(Ordering::SeqCst) >= 2, "expected retries on seg_002.ts");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mpv_handles_heavily_throttled_stream_with_buffering_and_zero_premature_eof() {
    let Some(fx) = fixtures() else {
        eprintln!("skipping mpv throttle test: mpv or ffmpeg not found on PATH");
        return;
    };

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let payload = Arc::new(fx.mkv.clone());

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let payload = payload.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = match sock.read(&mut buf).await {
                    Ok(n) if n > 0 => n,
                    _ => return,
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let (start, end, is_range) = parse_range(&req, payload.len());
                let slice = &payload[start..end];
                let head = if is_range {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                        slice.len(),
                        end.saturating_sub(1),
                        payload.len()
                    )
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        slice.len()
                    )
                };
                if sock.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                // Throttle to ~80 KiB/s (~640 kbps) with periodic 400ms pauses to force buffering loops.
                for (i, chunk) in slice.chunks(8 * 1024).enumerate() {
                    if sock.write_all(chunk).await.is_err() {
                        return;
                    }
                    let pause =
                        if i > 0 && i % 15 == 0 { Duration::from_millis(400) } else { Duration::from_millis(80) };
                    tokio::time::sleep(pause).await;
                }
                let _ = sock.shutdown().await;
            });
        }
    });

    let url = format!("http://{addr}/throttled.mkv");
    // Run at 3x playback speed so 640 kbps trickle starves cache and exercises paused-for-cache recovery.
    let trace = run_mpv_playback(&url, "throttle", 3.0, Duration::from_secs(30)).await;
    server.abort();

    assert!(trace.end_file_errors.is_empty(), "throttle: unexpected end-file error: {trace:?}");
    assert!(trace.duration >= 9.0, "throttle: expected ~10s duration, got {trace:?}");
    assert!(
        trace.eof_reached_at.is_some_and(|at| at >= trace.duration - 1.5),
        "throttle: premature EOF! trace={trace:?}"
    );
}
