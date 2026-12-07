//! Bad-connection integration tests for `polar-torrent` (`MediaRelay`, `serve::Server`, and
//! `Engine` over synthetic loopback servers and fault-injecting TCP proxies — zero external URLs).

use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
    create_torrent, AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, Session, SessionOptions,
};
use polar_torrent::hls::{
    ByteRange, HlsDescriptor, InitMap, MasterPlaylist, MediaPlaylist, MediaSegment, VariantStream,
};
use polar_torrent::serve::{Files, OpenFuture, Opened, Server};
use polar_torrent::{
    Engine, Limits, MediaRelay, Options, RelaySource, Request, UpstreamClient, UpstreamRequest, UpstreamResponse,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn scratch(name: &str) -> std::path::PathBuf {
    let root = std::env::var_os("POLAR_TORRENT_SCRATCH")
        .map_or_else(|| std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).to_path_buf(), Into::into);
    let dir = root.join(format!("polar-badnet-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn synthetic_payload(len: usize) -> Vec<u8> {
    (0..len as u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect()
}

fn path_from_url(url: &str) -> &str {
    let after_scheme = url.strip_prefix("http://").expect("http url");
    let slash = after_scheme.find('/').expect("path");
    &after_scheme[slash..]
}

fn parse_range_start(req: &str, total: usize) -> (usize, usize, bool) {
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

async fn http_exchange(addr: SocketAddr, raw_req: &str, timeout: Duration) -> io::Result<(String, Vec<u8>)> {
    let mut sock = TcpStream::connect(addr).await?;
    sock.write_all(raw_req.as_bytes()).await?;
    let mut all = Vec::new();
    tokio::time::timeout(timeout, sock.read_to_end(&mut all))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "http_exchange timed out"))??;
    let split = all
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "missing HTTP header terminator"))?;
    Ok((String::from_utf8_lossy(&all[..split]).into_owned(), all[split + 4..].to_vec()))
}

#[derive(Clone, Copy)]
enum FaultAction {
    /// Reply with HTTP 503/429 and close immediately.
    Status(u16, &'static str),
    /// Send valid 200/206 headers, write at most `bytes` of body, then close cleanly (FIN).
    TruncateFin(usize),
    /// Send valid 200/206 headers, write at most `bytes` of body, then hard-reset socket (RST).
    TruncateRst(usize),
    /// Send valid 200/206 headers, write `bytes` of body, then hold the socket open silently forever
    /// (simulating a half-open dead TCP peer so relay's `UPSTREAM_READ_TIMEOUT` must trigger Range resume).
    StallForeverAfter(usize),
    /// Deliver remaining range in small chunks with a delay between chunks.
    Trickle { chunk: usize, delay: Duration },
    /// Deliver full requested range normally.
    Full,
}

/// Starts a fault-injecting HTTP/1.1 origin on `127.0.0.1:0` that executes `script[hit]` on each
/// request (clamping to the last action once exhausted).
async fn spawn_fault_origin(
    payload: Vec<u8>,
    script: Vec<FaultAction>,
    accept_ranges: bool,
) -> (SocketAddr, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();
    let data = Arc::new(payload);
    let script = Arc::new(script);

    let task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let hits = hits_clone.clone();
            let data = data.clone();
            let script = script.clone();
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 4096];
                let n = match sock.read(&mut req_buf).await {
                    Ok(n) if n > 0 => n,
                    _ => return,
                };
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let hit = hits.fetch_add(1, Ordering::SeqCst);
                let action = script.get(hit).copied().unwrap_or_else(|| *script.last().unwrap_or(&FaultAction::Full));

                if let FaultAction::Status(code, reason) = action {
                    let resp = format!(
                        "HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\nRetry-After: 1\r\nConnection: close\r\n\r\n"
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                    return;
                }

                let (start, end, is_range) =
                    if accept_ranges { parse_range_start(&req, data.len()) } else { (0, data.len(), false) };
                let slice = &data[start..end];
                let ranges_hdr = if accept_ranges { "Accept-Ranges: bytes\r\n" } else { "Accept-Ranges: none\r\n" };
                let head = if is_range && accept_ranges {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Length: {}\r\n{ranges_hdr}Content-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                        slice.len(),
                        end.saturating_sub(1),
                        data.len()
                    )
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {}\r\n{ranges_hdr}Connection: close\r\n\r\n",
                        slice.len()
                    )
                };
                if sock.write_all(head.as_bytes()).await.is_err() {
                    return;
                }

                match action {
                    FaultAction::TruncateFin(limit) => {
                        let cut = limit.min(slice.len());
                        let _ = sock.write_all(&slice[..cut]).await;
                        let _ = sock.shutdown().await;
                    }
                    FaultAction::TruncateRst(limit) => {
                        let cut = limit.min(slice.len());
                        let _ = sock.write_all(&slice[..cut]).await;
                        let _ = sock.flush().await;
                        #[allow(deprecated)]
                        let _ = sock.set_linger(Some(Duration::ZERO));
                        drop(sock);
                    }
                    FaultAction::StallForeverAfter(limit) => {
                        let cut = limit.min(slice.len());
                        let _ = sock.write_all(&slice[..cut]).await;
                        let _ = sock.flush().await;
                        // Hold socket open without sending more bytes (half-open stall) until dropped.
                        tokio::time::sleep(Duration::from_secs(60)).await;
                    }
                    FaultAction::Trickle { chunk, delay } => {
                        for part in slice.chunks(chunk.max(1)) {
                            if sock.write_all(part).await.is_err() {
                                return;
                            }
                            tokio::time::sleep(delay).await;
                        }
                        let _ = sock.shutdown().await;
                    }
                    FaultAction::Full => {
                        let _ = sock.write_all(slice).await;
                        let _ = sock.shutdown().await;
                    }
                    FaultAction::Status(_, _) => unreachable!(),
                }
            });
        }
    });

    (addr, hits, task)
}

#[tokio::test]
async fn relay_resumes_mid_stream_tcp_fin_and_rst_drops_with_exact_bytes() {
    let payload = synthetic_payload(128 * 1024);
    // Hit 0: send 24 KiB then FIN; Hit 1: send 32 KiB then RST; Hit 2: send remaining bytes.
    let (origin_addr, hits, origin_task) = spawn_fault_origin(
        payload.clone(),
        vec![FaultAction::TruncateFin(24 * 1024), FaultAction::TruncateRst(32 * 1024), FaultAction::Full],
        true,
    )
    .await;

    let relay = MediaRelay::start().await.unwrap();
    let id = relay.register(RelaySource::Remote {
        url: format!("http://{origin_addr}/movie.mkv"),
        headers: vec![],
        content_type: None,
    });
    let path = path_from_url(&relay.loopback_url(id).unwrap()).to_owned();

    let (head, body) = http_exchange(
        relay.loopback_addr(),
        &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        Duration::from_secs(10),
    )
    .await
    .unwrap();

    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert_eq!(body.len(), payload.len(), "relay must resume transparently to full payload");
    assert_eq!(body, payload);
    assert!(hits.load(Ordering::SeqCst) >= 3, "expected upstream Range resumes, hits={}", hits.load(Ordering::SeqCst));

    origin_task.abort();
}

#[tokio::test]
async fn relay_recovers_from_half_open_upstream_stall_via_read_idle_timeout_and_range_resume() {
    let payload = synthetic_payload(64 * 1024);
    // Hit 0: write 16 KiB then stall silently (half-open TCP); Hit 1: finish full remaining Range.
    let (origin_addr, hits, origin_task) =
        spawn_fault_origin(payload.clone(), vec![FaultAction::StallForeverAfter(16 * 1024), FaultAction::Full], true)
            .await;

    let relay = MediaRelay::start().await.unwrap();
    let id = relay.register(RelaySource::Remote {
        url: format!("http://{origin_addr}/stalled.mkv"),
        headers: vec![],
        content_type: None,
    });
    let path = path_from_url(&relay.loopback_url(id).unwrap()).to_owned();

    let t0 = Instant::now();
    let (head, body) = http_exchange(
        relay.loopback_addr(),
        &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        Duration::from_secs(25),
    )
    .await
    .unwrap();

    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert_eq!(body, payload, "relay must recover from half-open stall via Range resume");
    assert!(hits.load(Ordering::SeqCst) >= 2, "expected reconnect after read idle timeout");
    assert!(t0.elapsed() >= Duration::from_secs(14), "should wait for UPSTREAM_READ_TIMEOUT before resuming");

    origin_task.abort();
}

#[tokio::test]
async fn relay_retries_transient_503_and_429_and_serves_trickled_stream() {
    let payload = synthetic_payload(32 * 1024);
    // Hit 0: 503; Hit 1: 429; Hit 2: slow trickle delivery (4 KiB every 15 ms).
    let (origin_addr, hits, origin_task) = spawn_fault_origin(
        payload.clone(),
        vec![
            FaultAction::Status(503, "Service Unavailable"),
            FaultAction::Status(429, "Too Many Requests"),
            FaultAction::Trickle { chunk: 4096, delay: Duration::from_millis(15) },
        ],
        true,
    )
    .await;

    let relay = MediaRelay::start().await.unwrap();
    let id = relay.register(RelaySource::Remote {
        url: format!("http://{origin_addr}/slow.mkv"),
        headers: vec![],
        content_type: None,
    });
    let path = path_from_url(&relay.loopback_url(id).unwrap()).to_owned();

    let (head, body) = http_exchange(
        relay.loopback_addr(),
        &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        Duration::from_secs(10),
    )
    .await
    .unwrap();

    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert_eq!(body, payload);
    assert_eq!(hits.load(Ordering::SeqCst), 3);

    origin_task.abort();
}

#[tokio::test]
async fn relay_preserves_missing_range_support_and_never_fabricates_accept_ranges() {
    let payload = synthetic_payload(8 * 1024);
    let (origin_addr, _hits, origin_task) = spawn_fault_origin(payload.clone(), vec![FaultAction::Full], false).await;

    let relay = MediaRelay::start().await.unwrap();
    let id = relay.register(RelaySource::Remote {
        url: format!("http://{origin_addr}/non-seekable.mkv"),
        headers: vec![],
        content_type: None,
    });
    let path = path_from_url(&relay.loopback_url(id).unwrap()).to_owned();

    let (head, body) = http_exchange(
        relay.loopback_addr(),
        &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        Duration::from_secs(5),
    )
    .await
    .unwrap();

    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert!(
        !head.to_ascii_lowercase().contains("accept-ranges: bytes"),
        "must not fabricate Accept-Ranges: bytes:\n{head}"
    );
    assert_eq!(body, payload);

    origin_task.abort();
}

#[tokio::test]
async fn relay_resumes_https_upstream_client_on_mid_stream_drop_and_serves_hls_segments() {
    let payload = synthetic_payload(64 * 1024);
    let attempts = Arc::new(AtomicUsize::new(0));

    struct TruncatingBody {
        data: Vec<u8>,
        pos: usize,
        fail_after: Option<usize>,
    }
    impl AsyncRead for TruncatingBody {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            if let Some(limit) = self.fail_after {
                if self.pos >= limit {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::ConnectionReset,
                        "simulated mid-stream reset",
                    )));
                }
            }
            let max_end = self.fail_after.map_or(self.data.len(), |l| l.min(self.data.len()));
            let avail = max_end.saturating_sub(self.pos);
            if avail == 0 {
                return Poll::Ready(Ok(()));
            }
            let n = avail.min(buf.remaining()).min(4096);
            buf.put_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Poll::Ready(Ok(()))
        }
    }

    struct FlakyHttpsClient {
        payload: Vec<u8>,
        attempts: Arc<AtomicUsize>,
    }
    impl UpstreamClient for FlakyHttpsClient {
        fn send(&self, req: UpstreamRequest) -> Pin<Box<dyn Future<Output = io::Result<UpstreamResponse>> + Send>> {
            let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
            let data = self.payload.clone();
            Box::pin(async move {
                let (start, end) = match req.range.as_deref() {
                    Some(r) => {
                        let rest = r.strip_prefix("bytes=").unwrap_or("0-");
                        let mut parts = rest.splitn(2, '-');
                        let s = parts.next().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(data.len());
                        let e = parts
                            .next()
                            .filter(|v| !v.is_empty())
                            .and_then(|v| v.parse::<usize>().ok())
                            .map(|v| (v + 1).min(data.len()))
                            .unwrap_or(data.len());
                        (s, e.max(s))
                    }
                    None => (0, data.len()),
                };
                let slice = data[start..end].to_vec();
                let is_partial = req.range.is_some();
                let fail_after = if attempt == 0 { Some(16 * 1024) } else { None };
                Ok(UpstreamResponse {
                    status: if is_partial { 206 } else { 200 },
                    reason: if is_partial { "Partial Content" } else { "OK" }.into(),
                    content_type: Some("video/mp4".into()),
                    content_length: Some(slice.len() as u64),
                    content_range: is_partial
                        .then(|| format!("bytes {start}-{}/{}", end.saturating_sub(1), data.len())),
                    accept_ranges: Some("bytes".into()),
                    body: Box::new(TruncatingBody { data: slice, pos: 0, fail_after }),
                })
            })
        }
    }

    let relay = MediaRelay::start_with_upstream(Arc::new(FlakyHttpsClient {
        payload: payload.clone(),
        attempts: attempts.clone(),
    }))
    .await
    .unwrap();

    let stream_id = relay.register(RelaySource::Remote {
        url: "https://media.example.invalid/fmp4-stream.mp4".into(),
        headers: vec![],
        content_type: Some("video/mp4".into()),
    });
    let stream_url = relay.loopback_url(stream_id).unwrap();
    let media = MediaPlaylist::vod(
        InitMap::new(&stream_url, Some(ByteRange::new(0, 1024))),
        vec![MediaSegment::new(&stream_url, 4.0, Some(ByteRange::new(1024, (payload.len() - 1024) as u64)))],
    );
    let master = MasterPlaylist::new(vec![VariantStream::hdr10("media.m3u8", 8_000_000, (1920, 1080), 24.0, None)]);
    let (master_id, _) = relay.register_hls(&HlsDescriptor::new(master, media));

    // Fetch master playlist + full media segment over the flaky HTTPS upstream.
    let master_path = path_from_url(&relay.loopback_url(master_id).unwrap()).to_owned();
    let (m_head, _) = http_exchange(
        relay.loopback_addr(),
        &format!("GET {master_path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        Duration::from_secs(5),
    )
    .await
    .unwrap();
    assert!(m_head.starts_with("HTTP/1.1 200 OK"), "{m_head}");

    let stream_path = path_from_url(&stream_url).to_owned();
    let (s_head, s_body) = http_exchange(
        relay.loopback_addr(),
        &format!(
            "GET {stream_path} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=1024-{}\r\nConnection: close\r\n\r\n",
            payload.len() - 1
        ),
        Duration::from_secs(10),
    )
    .await
    .unwrap();
    assert!(s_head.starts_with("HTTP/1.1 206 Partial Content"), "{s_head}");
    assert_eq!(s_body, &payload[1024..]);
    assert!(attempts.load(Ordering::SeqCst) >= 2, "expected HTTPS Range resume after mid-stream reset");
}

#[tokio::test]
async fn serve_slow_stalled_body_past_keep_alive_timeout_completes_without_premature_eof() {
    /// Body that delivers the first half, stalls for `stall` (> 5s KEEP_ALIVE_TIMEOUT), then sends the rest.
    struct StallingBody {
        data: Vec<u8>,
        pos: usize,
        stall_at: usize,
        stalled: bool,
        sleep: Option<Pin<Box<tokio::time::Sleep>>>,
        stall_dur: Duration,
    }

    impl AsyncRead for StallingBody {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            if !self.stalled && self.pos >= self.stall_at {
                let dur = self.stall_dur;
                let timer = self.sleep.get_or_insert_with(|| Box::pin(tokio::time::sleep(dur)));
                if timer.as_mut().poll(cx).is_pending() {
                    return Poll::Pending;
                }
                self.stalled = true;
                self.sleep = None;
            }
            if self.pos >= self.data.len() {
                return Poll::Ready(Ok(()));
            }
            let cap = if !self.stalled { self.stall_at - self.pos } else { self.data.len() - self.pos };
            let n = cap.min(buf.remaining()).max(1).min(self.data.len() - self.pos);
            buf.put_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Poll::Ready(Ok(()))
        }
    }

    impl AsyncSeek for StallingBody {
        fn start_seek(mut self: Pin<&mut Self>, pos: io::SeekFrom) -> io::Result<()> {
            let next = match pos {
                io::SeekFrom::Start(n) => n as usize,
                io::SeekFrom::Current(d) => (self.pos as i64 + d).max(0) as usize,
                io::SeekFrom::End(d) => (self.data.len() as i64 + d).max(0) as usize,
            };
            self.pos = next.min(self.data.len());
            Ok(())
        }
        fn poll_complete(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<u64>> {
            Poll::Ready(Ok(self.pos as u64))
        }
    }

    struct SlowFiles(Vec<u8>, Duration);
    impl Files for SlowFiles {
        fn open(&self, id: u64) -> OpenFuture {
            let data = self.0.clone();
            let dur = self.1;
            Box::pin(async move {
                (id == 1).then(|| Opened {
                    len: data.len() as u64,
                    body: Box::new(StallingBody {
                        stall_at: data.len() / 2,
                        data,
                        pos: 0,
                        stalled: false,
                        sleep: None,
                        stall_dur: dur,
                    }),
                    cancel: None,
                })
            })
        }
    }

    let payload = synthetic_payload(16 * 1024);
    // Stall 5.3s (> serve.rs KEEP_ALIVE_TIMEOUT of 5s) mid-body to verify active reads are never cut short.
    let server = Server::start(Arc::new(SlowFiles(payload.clone(), Duration::from_millis(5300)))).await.unwrap();
    let link = server.url(1, Some("mkv"));
    let path = path_from_url(&link).to_owned();
    let addr: SocketAddr = link.strip_prefix("http://").unwrap().split('/').next().unwrap().parse().unwrap();

    let t0 = Instant::now();
    let (head, body) = http_exchange(
        addr,
        &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        Duration::from_secs(12),
    )
    .await
    .unwrap();

    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert!(t0.elapsed() >= Duration::from_secs(5), "test should actually wait across the stall");
    assert_eq!(body, payload);
}

/// Starts a throttled & flaky TCP proxy in front of `upstream`: caps transfer rate and drops the
/// first proxied connection after `drop_after_bytes` to simulate an intermittent peer on a poor link.
async fn spawn_flaky_peer_proxy(
    upstream: SocketAddr,
    bytes_per_tick: usize,
    tick: Duration,
    drop_after_bytes: usize,
) -> (SocketAddr, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let proxy_addr = listener.local_addr().unwrap();
    let dropped_once = Arc::new(AtomicBool::new(false));
    let conn_count = Arc::new(AtomicUsize::new(0));
    let conn_count_clone = conn_count.clone();

    let task = tokio::spawn(async move {
        loop {
            let Ok((client, _)) = listener.accept().await else { break };
            let dropped_once = dropped_once.clone();
            let conn_count = conn_count_clone.clone();
            tokio::spawn(async move {
                conn_count.fetch_add(1, Ordering::SeqCst);
                let Ok(server) = TcpStream::connect(upstream).await else { return };
                let (mut cr, mut cw) = client.into_split();
                let (mut sr, mut sw) = server.into_split();

                let c2s = tokio::spawn(async move {
                    let mut buf = vec![0u8; bytes_per_tick.max(512)];
                    while let Ok(n) = cr.read(&mut buf).await {
                        if n == 0 || sw.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                    }
                });

                let mut buf = vec![0u8; bytes_per_tick.max(512)];
                let mut total = 0usize;
                let should_drop = !dropped_once.swap(true, Ordering::SeqCst);
                while let Ok(n) = sr.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    if cw.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                    total += n;
                    if should_drop && total >= drop_after_bytes {
                        // Simulate mid-transfer peer TCP reset; client engine must reconnect & finish.
                        break;
                    }
                    tokio::time::sleep(tick).await;
                }
                c2s.abort();
            });
        }
    });

    (proxy_addr, conn_count, task)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn engine_recovers_from_throttled_and_intermittent_peer_without_premature_eof() {
    const PIECE: usize = 16 * 1024;
    let film = synthetic_payload(16 * PIECE); // 256 KiB across 16 pieces
    let root = scratch("flaky-sharer");
    let cache = scratch("flaky-cache");

    let pack = root.join("pack");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(pack.join("film.mkv"), &film).unwrap();
    let created = create_torrent(
        &pack,
        CreateTorrentOptions { piece_length: Some(PIECE as u32), ..Default::default() },
        &BlockingSpawner::new(2),
    )
    .await
    .unwrap();
    let hash = created.info_hash().as_string();
    let torrent_bytes = created.as_bytes().unwrap();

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
            AddTorrent::from_bytes(torrent_bytes),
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

    // Throttle to ~256 KiB/s and sever the first peer TCP connection after 48 KiB.
    let (flaky_peer, proxy_conns, proxy_task) =
        spawn_flaky_peer_proxy(sharer_session.listen_addr().unwrap(), 4096, Duration::from_millis(15), 48 * 1024).await;

    let engine = Engine::start_with(
        cache.clone(),
        Options {
            dht: false,
            initial_peers: vec![flaky_peer],
            metadata_timeout: Duration::from_secs(20),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let steps = Arc::new(Mutex::new(Vec::new()));
    let log = steps.clone();
    let opened = engine
        .open(
            &Request { info_hash: hash.clone(), file_idx: Some(0), ..Default::default() },
            Limits::default(),
            Arc::new(move |s| log.lock().unwrap().push(s)),
        )
        .await
        .unwrap();

    let path = path_from_url(&opened.url).to_owned();
    let addr: SocketAddr = opened.url.strip_prefix("http://").unwrap().split('/').next().unwrap().parse().unwrap();

    // Stream full file from local serve.rs while peer is throttled and drops once mid-flight.
    let (head, body) = http_exchange(
        addr,
        &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        Duration::from_secs(30),
    )
    .await
    .unwrap();

    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    assert_eq!(body.len(), film.len(), "serve.rs must not emit premature EOF on peer drop");
    assert_eq!(body, film);
    assert!(
        proxy_conns.load(Ordering::SeqCst) >= 2,
        "engine should reconnect to peer after drop, conns={}",
        proxy_conns.load(Ordering::SeqCst)
    );

    // Seek back to start via Range after download completes (verifying flushed/cached data integrity).
    let (r_head, r_body) = http_exchange(
        addr,
        &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=0-65535\r\nConnection: close\r\n\r\n"),
        Duration::from_secs(10),
    )
    .await
    .unwrap();
    assert!(r_head.starts_with("HTTP/1.1 206 Partial Content"), "{r_head}");
    assert_eq!(r_body, &film[..65_536]);

    engine.shutdown().await;
    proxy_task.abort();
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_dir_all(&root);
}
