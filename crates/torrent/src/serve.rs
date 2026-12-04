//! A loopback HTTP server that hands the player the file being fetched, with
//! byte ranges so it can seek. Only this machine can reach it (127.0.0.1),
//! and only with the random token in the link.
//!
//! Honors `Connection: keep-alive` when requested (e.g. FFmpeg/mpv container
//! probes and bounded range reads) and closes immediately otherwise.

use std::fmt::Write as _;
use std::future::Future;
use std::io;
use std::net::Ipv4Addr;
#[cfg(test)]
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A readable, seekable file body.
pub trait Body: AsyncRead + AsyncSeek + Send + Unpin {}
impl<T: AsyncRead + AsyncSeek + Send + Unpin> Body for T {}

/// One file opened for a request.
pub struct Opened {
    pub body: Box<dyn Body>,
    pub len: u64,
}

pub type OpenFuture = Pin<Box<dyn Future<Output = Option<Opened>> + Send>>;

/// What the server serves: file `id`, or `None` once it's gone.
pub trait Files: Send + Sync + 'static {
    fn open(&self, id: u64) -> OpenFuture;

    /// Fast-path file length lookup used by `HEAD` requests so they don't have
    /// to allocate an underlying stream handle. Returns `None` to fall back to `open()`.
    fn len(&self, _id: u64) -> Option<u64> {
        None
    }
}

/// The longest request head read; players send a few hundred bytes.
const MAX_HEAD: usize = 8 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(5);
/// Connections answered at once; a player uses one or two. Past it a new one is closed unanswered.
const MAX_CONNECTIONS: usize = 16;
/// Transfer chunk size (256 KiB): 32x fewer `FileStream::poll_read` lock/syscall cycles than 8 KiB `tokio::io::copy`.
const COPY_BUF_SIZE: usize = 256 * 1024;
const MAX_POOLED_BUFS: usize = 4;

#[derive(Default)]
struct BufPool(Mutex<Vec<Vec<u8>>>);

impl BufPool {
    fn take(self: &Arc<Self>) -> PooledBuf {
        let buf = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop()
            .unwrap_or_else(|| vec![0u8; COPY_BUF_SIZE]);
        PooledBuf { buf, pool: self.clone() }
    }
}

struct PooledBuf {
    buf: Vec<u8>,
    pool: Arc<BufPool>,
}

impl Drop for PooledBuf {
    fn drop(&mut self) {
        let buf = std::mem::take(&mut self.buf);
        if buf.len() == COPY_BUF_SIZE {
            let mut pool = self.pool.0.lock().unwrap_or_else(PoisonError::into_inner);
            if pool.len() < MAX_POOLED_BUFS {
                pool.push(buf);
            }
        }
    }
}

pub struct Server {
    #[cfg(test)]
    addr: SocketAddr,
    #[cfg(test)]
    token: String,
    base_url: String,
}

impl Server {
    /// Listen on a free loopback port and serve `files` until the runtime ends.
    pub async fn start(files: Arc<dyn Files>) -> io::Result<Server> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let addr = listener.local_addr()?;
        let token = token()?;
        let base_url = format!("http://{addr}/{token}/");
        let prefix = Arc::<str>::from(format!("/{token}/"));
        let open = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
        let pool = Arc::new(BufPool::default());
        tokio::spawn(async move {
            loop {
                let socket = match listener.accept().await {
                    Ok((socket, _)) => socket,
                    // Out of file handles, say: wait a moment rather than spin.
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                };
                // Disable Nagle so response headers and small container probes aren't stalled by Delayed ACK.
                let _ = socket.set_nodelay(true);
                let Ok(permit) = open.clone().try_acquire_owned() else { continue };
                let (files, prefix, pool) = (files.clone(), prefix.clone(), pool.clone());
                tokio::spawn(async move {
                    if let Err(e) = answer(socket, &*files, &prefix, &pool).await {
                        tracing::debug!("stream request ended: {e}");
                    }
                    drop(permit);
                });
            }
        });
        Ok(Server {
            #[cfg(test)]
            addr,
            #[cfg(test)]
            token,
            base_url,
        })
    }

    /// The link for file `id`. `ext` ("mkv") lets the player guess the format;
    /// the file's own name stays out of the link (and so out of logs).
    pub fn url(&self, id: u64, ext: Option<&str>) -> String {
        let ext = ext.filter(|e| !e.is_empty() && e.len() <= 5 && e.bytes().all(|b| b.is_ascii_alphanumeric()));
        match ext {
            Some(e) => format!("{}{id}/video.{e}", self.base_url),
            None => format!("{}{id}/video", self.base_url),
        }
    }

    /// Whether `url` is one of this server's links.
    pub fn owns(&self, url: &str) -> bool {
        url.starts_with(&self.base_url)
    }
}

fn token() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(32);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    Ok(out)
}

async fn answer(mut socket: TcpStream, files: &dyn Files, prefix: &str, pool: &Arc<BufPool>) -> io::Result<()> {
    let mut head_buf = [0u8; MAX_HEAD];
    let mut filled = 0usize;
    let mut resp_buf = String::with_capacity(256);
    let mut first = true;

    loop {
        let timeout = if first { HEAD_TIMEOUT } else { KEEP_ALIVE_TIMEOUT };
        let head_len = match tokio::time::timeout(timeout, read_head(&mut socket, &mut head_buf, &mut filled)).await {
            Ok(Ok(Some(n))) => n,
            Ok(Ok(None)) if !first => return Ok(()),
            Ok(Ok(None)) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed before the request ended")),
            Ok(Err(e)) => return Err(e),
            Err(_) if !first => return Ok(()),
            Err(_) => return Err(io::Error::new(io::ErrorKind::TimedOut, "no request")),
        };
        first = false;

        let parsed = match std::str::from_utf8(&head_buf[..head_len]) {
            Ok(s) => parse(s, prefix),
            Err(_) => {
                let lossy = String::from_utf8_lossy(&head_buf[..head_len]);
                parse(&lossy, prefix)
            }
        };

        // Shift any pipelined bytes to the front of `head_buf` before serving the response.
        let consumed = head_len + 4;
        if filled > consumed {
            head_buf.copy_within(consumed..filled, 0);
        }
        filled -= consumed;

        let request = match parsed {
            Ok(r) => r,
            Err(status) => return reply_error(&mut socket, &mut resp_buf, status, None).await,
        };

        // Fast path for `HEAD`: avoid opening a `FileStream` when `Files::len()` knows the length.
        if request.head {
            let file_len = match files.len(request.id) {
                Some(len) => len,
                None => match files.open(request.id).await {
                    Some(f) => f.len,
                    None => return reply_error(&mut socket, &mut resp_buf, 404, None).await,
                },
            };
            let Some((start, end)) = span(request.range, file_len) else {
                return reply_error(&mut socket, &mut resp_buf, 416, Some(file_len)).await;
            };
            let len = end - start;
            reply_ok(&mut socket, &mut resp_buf, &request, file_len, start, end, len).await?;
            if !request.keep_alive {
                return Ok(());
            }
            continue;
        }

        let Some(mut file) = files.open(request.id).await else {
            return reply_error(&mut socket, &mut resp_buf, 404, None).await;
        };
        let Some((start, end)) = span(request.range, file.len) else {
            return reply_error(&mut socket, &mut resp_buf, 416, Some(file.len)).await;
        };
        let len = end - start;
        if len > 0 && start > 0 {
            // Seek BEFORE writing headers so `TorrentStreams` immediately focuses on `start`
            // rather than `0`, and any seek error fails cleanly before committing HTTP 206.
            file.body.seek(io::SeekFrom::Start(start)).await?;
        }
        reply_ok(&mut socket, &mut resp_buf, &request, file.len, start, end, len).await?;

        if len > 0 {
            let mut transfer = pool.take();
            let completed = copy_range(&mut *file.body, &mut socket, len, &mut transfer.buf).await?;
            // Drop `file` (and its `FileStream` / semaphore permit) immediately when transfer ends!
            drop(file);
            if !completed {
                return Ok(());
            }
        } else {
            drop(file);
        }

        if !request.keep_alive {
            return Ok(());
        }
    }
}

/// Streams `remaining` bytes from `body` to `socket` using a large caller-supplied buffer.
///
/// While `body.read()` is pending (waiting on a BitTorrent piece), concurrently monitors
/// `socket.peek()` so client disconnects (e.g. player seeking away and closing the old TCP
/// connection) abort immediately instead of leaving zombie `FileStream`s alive.
///
/// Returns `Ok(true)` if the entire range was written, or `Ok(false)` if the client closed early.
async fn copy_range(body: &mut dyn Body, socket: &mut TcpStream, mut remaining: u64, buf: &mut [u8]) -> io::Result<bool> {
    let mut peek_byte = [0u8; 1];
    while remaining > 0 {
        let want = remaining.min(buf.len() as u64) as usize;
        let n = tokio::select! {
            biased;
            res = body.read(&mut buf[..want]) => res?,
            closed = wait_peer_closed(socket, &mut peek_byte) => {
                return match closed {
                    Ok(()) => Ok(false),
                    Err(e) => Err(e),
                };
            }
        };
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "file ended early"));
        }
        socket.write_all(&buf[..n]).await?;
        remaining -= n as u64;
    }
    Ok(true)
}

/// Resolves when the peer closes its TCP connection (`FIN` -> `Ok(())`, `RST` -> `Err`).
/// If the peer pipelined a next keep-alive request (`n > 0`), leaves the bytes unconsumed
/// and pends until the current response finishes.
async fn wait_peer_closed(socket: &TcpStream, peek_byte: &mut [u8; 1]) -> io::Result<()> {
    match socket.peek(peek_byte).await {
        Ok(0) => Ok(()),
        Ok(_) => std::future::pending().await,
        Err(e) => Err(e),
    }
}

/// Reads until `\r\n\r\n` into `buf[..*filled]`, returning `Ok(Some(head_len))` or `Ok(None)` on
/// clean EOF before any bytes of a new request arrive.
async fn read_head(socket: &mut TcpStream, buf: &mut [u8; MAX_HEAD], filled: &mut usize) -> io::Result<Option<usize>> {
    let mut scan_from = 0usize;
    loop {
        if *filled >= 4 {
            if let Some(rel) = buf[scan_from..*filled].windows(4).position(|w| w == b"\r\n\r\n") {
                return Ok(Some(scan_from + rel));
            }
            scan_from = filled.saturating_sub(3);
        }
        if *filled == MAX_HEAD {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "request too long"));
        }
        let n = socket.read(&mut buf[*filled..]).await?;
        if n == 0 {
            return if *filled == 0 {
                Ok(None)
            } else {
                Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed before the request ended"))
            };
        }
        *filled += n;
    }
}

#[derive(Debug, PartialEq)]
struct Request {
    id: u64,
    ext: String,
    head: bool,
    keep_alive: bool,
    range: Option<Range>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Range {
    /// `bytes=a-` or `bytes=a-b` (b inclusive).
    From(u64, Option<u64>),
    /// `bytes=-n`: the last n bytes.
    Last(u64),
}

/// The request line, `Connection`, and `Range` header; an HTTP status for anything else.
fn parse(head: &str, prefix: &str) -> Result<Request, u16> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
    let head = match method {
        "GET" => false,
        "HEAD" => true,
        _ => return Err(405),
    };
    let rest = strip_token(target, prefix).ok_or(404u16)?;
    let (id, name) = rest.split_once('/').ok_or(404u16)?;
    let id = id.parse().map_err(|_| 404u16)?;
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let mut range = None;
    let mut keep_alive = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else { continue };
        let name = name.trim();
        if name.eq_ignore_ascii_case("range") {
            range = Some(parse_range(value.trim()).ok_or(416u16)?);
        } else if name.eq_ignore_ascii_case("connection") {
            keep_alive = value.split(',').any(|t| t.trim().eq_ignore_ascii_case("keep-alive"));
        }
    }
    Ok(Request { id, ext, head, keep_alive, range })
}

/// `target` after `prefix` (the token), compared in full so the time taken doesn't tell how much of
/// a guess was right.
fn strip_token<'a>(target: &'a str, prefix: &str) -> Option<&'a str> {
    let head = target.as_bytes().get(..prefix.len())?;
    let differs = head.iter().zip(prefix.as_bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b));
    // Equal bytes up to a char boundary: the slice below can't split a character.
    (differs == 0).then(|| &target[prefix.len()..])
}

fn parse_range(value: &str) -> Option<Range> {
    let spec = value.strip_prefix("bytes=")?;
    // One range only; players never ask for several.
    if spec.contains(',') {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() {
        return b.parse().ok().map(Range::Last);
    }
    let start = a.parse().ok()?;
    let end = if b.is_empty() { None } else { Some(b.parse().ok()?) };
    Some(Range::From(start, end))
}

/// `[start, end)` within a file of `len` bytes, or `None` if it can't be served.
fn span(range: Option<Range>, len: u64) -> Option<(u64, u64)> {
    match range {
        None => Some((0, len)),
        Some(Range::From(start, end)) => {
            let end = end.map_or(len, |e| e.saturating_add(1).min(len));
            (start < len && start < end).then_some((start, end))
        }
        Some(Range::Last(n)) => (n > 0 && len > 0).then(|| (len.saturating_sub(n), len)),
    }
}

fn mime(ext: &str) -> &'static str {
    match ext {
        "mkv" => "video/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "ts" | "m2ts" => "video/mp2t",
        "mov" => "video/quicktime",
        _ => "application/octet-stream",
    }
}

async fn reply_ok(
    socket: &mut TcpStream,
    buf: &mut String,
    request: &Request,
    file_len: u64,
    start: u64,
    end: u64,
    len: u64,
) -> io::Result<()> {
    buf.clear();
    let conn = if request.keep_alive { "keep-alive" } else { "close" };
    if request.range.is_some() {
        let _ = write!(
            buf,
            "HTTP/1.1 206 Partial Content\r\nConnection: {conn}\r\nContent-Type: {}\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{}/{file_len}\r\n\r\n",
            mime(&request.ext),
            end.saturating_sub(1),
        );
    } else {
        let _ = write!(
            buf,
            "HTTP/1.1 200 OK\r\nConnection: {conn}\r\nContent-Type: {}\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\n\r\n",
            mime(&request.ext),
        );
    }
    socket.write_all(buf.as_bytes()).await
}

async fn reply_error(socket: &mut TcpStream, buf: &mut String, status: u16, range_total: Option<u64>) -> io::Result<()> {
    buf.clear();
    let reason = match status {
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        _ => "Error",
    };
    let _ = write!(buf, "HTTP/1.1 {status} {reason}\r\nConnection: close\r\n");
    if let Some(total) = range_total {
        let _ = write!(buf, "Content-Range: bytes */{total}\r\n");
    }
    buf.push_str("Content-Length: 0\r\n\r\n");
    socket.write_all(buf.as_bytes()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::task::{Context, Poll};

    struct Memory(Vec<u8>);

    impl Files for Memory {
        fn open(&self, id: u64) -> OpenFuture {
            let data = self.0.clone();
            Box::pin(
                async move { (id == 7).then(|| Opened { len: data.len() as u64, body: Box::new(Cursor::new(data)) }) },
            )
        }
    }

    #[test]
    fn parses_requests() {
        let p = "/tok/";
        assert_eq!(
            parse("GET /tok/7/video.MKV HTTP/1.1\r\nHost: x\r\nrange: bytes=10-", p),
            Ok(Request { id: 7, ext: "mkv".into(), head: false, keep_alive: false, range: Some(Range::From(10, None)) })
        );
        assert_eq!(
            parse("GET /tok/7/video.mkv HTTP/1.1\r\nHost: x\r\nConnection: keep-alive", p).map(|r| r.keep_alive),
            Ok(true)
        );
        assert_eq!(parse("HEAD /tok/7/video HTTP/1.1", p).map(|r| (r.head, r.ext)), Ok((true, String::new())));
        assert_eq!(parse("GET /other/7/video.mkv HTTP/1.1", p), Err(404));
        assert_eq!(parse("GET /tok/x/video.mkv HTTP/1.1", p), Err(404));
        assert_eq!(parse("POST /tok/7/video.mkv HTTP/1.1", p), Err(405));
        assert_eq!(parse("GET /tok/7/video.mkv HTTP/1.1\r\nRange: bytes=0-1,5-6", p), Err(416));
    }

    #[test]
    fn spans() {
        assert_eq!(span(None, 100), Some((0, 100)));
        assert_eq!(span(Some(Range::From(10, Some(19))), 100), Some((10, 20)));
        assert_eq!(span(Some(Range::From(90, Some(500))), 100), Some((90, 100)));
        assert_eq!(span(Some(Range::From(100, None)), 100), None);
        assert_eq!(span(Some(Range::Last(30)), 100), Some((70, 100)));
        assert_eq!(span(Some(Range::Last(300)), 100), Some((0, 100)));
        assert_eq!(span(Some(Range::From(20, Some(10))), 100), None);
    }

    #[test]
    fn links_carry_no_file_name() {
        let server = Server {
            addr: "127.0.0.1:5000".parse().unwrap(),
            token: "abc".into(),
            base_url: "http://127.0.0.1:5000/abc/".into(),
        };
        assert_eq!(server.url(3, Some("mkv")), "http://127.0.0.1:5000/abc/3/video.mkv");
        assert_eq!(server.url(3, Some("../x")), "http://127.0.0.1:5000/abc/3/video");
        assert!(server.owns("http://127.0.0.1:5000/abc/3/video.mkv"));
        assert!(!server.owns("http://127.0.0.1:5000/abd/3/video.mkv"));
    }

    async fn get(server: &Server, path: &str, range: Option<&str>) -> (String, Vec<u8>) {
        let mut socket = TcpStream::connect(server.addr).await.unwrap();
        let range = range.map(|r| format!("Range: {r}\r\n")).unwrap_or_default();
        socket.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n{range}\r\n").as_bytes()).await.unwrap();
        let mut all = Vec::new();
        socket.read_to_end(&mut all).await.unwrap();
        let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8_lossy(&all[..split]).into_owned(), all[split + 4..].to_vec())
    }

    #[tokio::test]
    async fn serves_ranges_over_loopback() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        let server = Server::start(Arc::new(Memory(data.clone()))).await.unwrap();
        let link = server.url(7, Some("mkv"));
        let path = &link[link.find(&format!("/{}", server.token)).unwrap()..];

        let (head, body) = get(&server, path, None).await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(head.contains("Content-Type: video/x-matroska") && head.contains("Content-Length: 1000"));
        assert_eq!(body, data);

        let (head, body) = get(&server, path, Some("bytes=100-199")).await;
        assert!(head.starts_with("HTTP/1.1 206") && head.contains("Content-Range: bytes 100-199/1000"), "{head}");
        assert_eq!(body, &data[100..200]);

        let (head, body) = get(&server, path, Some("bytes=-10")).await;
        assert!(head.contains("Content-Range: bytes 990-999/1000"));
        assert_eq!(body, &data[990..]);

        let (head, _) = get(&server, path, Some("bytes=5000-")).await;
        assert!(head.starts_with("HTTP/1.1 416") && head.contains("bytes */1000"), "{head}");

        let (head, _) = get(&server, &path.replace("/7/", "/8/"), None).await;
        assert!(head.starts_with("HTTP/1.1 404"));
        let (head, _) = get(&server, "/wrong-token/7/video.mkv", None).await;
        assert!(head.starts_with("HTTP/1.1 404"));
    }

    #[tokio::test]
    async fn head_uses_len_fast_path_and_keep_alive_reuses_connection() {
        struct LenOnly {
            data: Vec<u8>,
            opens: Arc<AtomicUsize>,
        }
        impl Files for LenOnly {
            fn open(&self, id: u64) -> OpenFuture {
                self.opens.fetch_add(1, Ordering::SeqCst);
                let data = self.data.clone();
                Box::pin(async move {
                    (id == 7).then(|| Opened { len: data.len() as u64, body: Box::new(Cursor::new(data)) })
                })
            }
            fn len(&self, id: u64) -> Option<u64> {
                (id == 7).then_some(self.data.len() as u64)
            }
        }

        let opens = Arc::new(AtomicUsize::new(0));
        let data: Vec<u8> = (0..500u32).map(|i| (i % 251) as u8).collect();
        let server = Server::start(Arc::new(LenOnly { data: data.clone(), opens: opens.clone() })).await.unwrap();
        let link = server.url(7, Some("mp4"));
        let path = &link[link.find(&format!("/{}", server.token)).unwrap()..];

        // Single TCP socket: HEAD (keep-alive) -> Range GET (keep-alive) -> Range GET (close)
        let mut sock = TcpStream::connect(server.addr).await.unwrap();
        sock.write_all(format!("HEAD {path} HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut buf = vec![0u8; 512];
        let n = sock.read(&mut buf).await.unwrap();
        let head1 = std::str::from_utf8(&buf[..n]).unwrap();
        assert!(head1.starts_with("HTTP/1.1 200") && head1.contains("Content-Length: 500"), "{head1}");
        assert_eq!(opens.load(Ordering::SeqCst), 0, "HEAD must not call open() when len() is implemented");

        sock.write_all(
            format!("GET {path} HTTP/1.1\r\nHost: x\r\nRange: bytes=10-19\r\nConnection: close\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
        let mut rest = Vec::new();
        sock.read_to_end(&mut rest).await.unwrap();
        let split = rest.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        assert!(std::str::from_utf8(&rest[..split]).unwrap().starts_with("HTTP/1.1 206"));
        assert_eq!(&rest[split + 4..], &data[10..20]);
        assert_eq!(opens.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn pending_stream_body_drops_immediately_when_client_disconnects() {
        struct PendingBody(Arc<AtomicBool>);
        impl Drop for PendingBody {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        impl AsyncRead for PendingBody {
            fn poll_read(
                self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                _buf: &mut tokio::io::ReadBuf<'_>,
            ) -> Poll<io::Result<()>> {
                Poll::Pending
            }
        }
        impl AsyncSeek for PendingBody {
            fn start_seek(self: Pin<&mut Self>, _pos: io::SeekFrom) -> io::Result<()> {
                Ok(())
            }
            fn poll_complete(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<u64>> {
                Poll::Ready(Ok(0))
            }
        }
        struct Stalled(Arc<AtomicBool>);
        impl Files for Stalled {
            fn open(&self, id: u64) -> OpenFuture {
                let dropped = self.0.clone();
                Box::pin(async move { (id == 1).then(|| Opened { len: 1024, body: Box::new(PendingBody(dropped)) }) })
            }
        }

        let dropped = Arc::new(AtomicBool::new(false));
        let server = Server::start(Arc::new(Stalled(dropped.clone()))).await.unwrap();
        let link = server.url(1, Some("mkv"));
        let path = &link[link.find(&format!("/{}", server.token)).unwrap()..];

        let mut sock = TcpStream::connect(server.addr).await.unwrap();
        sock.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).await.unwrap();
        // Wait for HTTP 200 headers so we know `copy_range` is parked in `PendingBody::poll_read`.
        let mut hdr = [0u8; 256];
        let n = sock.read(&mut hdr).await.unwrap();
        assert!(std::str::from_utf8(&hdr[..n]).unwrap().starts_with("HTTP/1.1 200"));
        assert!(!dropped.load(Ordering::SeqCst));

        // Simulate mpv seeking away and closing the old TCP connection.
        drop(sock);
        for _ in 0..50 {
            if dropped.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(dropped.load(Ordering::SeqCst), "stalled Body must drop promptly on client disconnect");
    }

    #[tokio::test]
    async fn idle_connections_past_the_limit_are_closed() {
        let server = Server::start(Arc::new(Memory(vec![1; 10]))).await.unwrap();
        let mut held = Vec::new();
        for _ in 0..MAX_CONNECTIONS {
            held.push(TcpStream::connect(server.addr).await.unwrap());
        }
        // Each held connection has been taken in before the next one knocks.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mut extra = TcpStream::connect(server.addr).await.unwrap();
        let mut buf = [0u8; 16];
        let read = tokio::time::timeout(Duration::from_secs(2), extra.read(&mut buf)).await;
        assert!(matches!(read, Ok(Ok(0)) | Ok(Err(_))), "{read:?}");

        // One lets go: a new request is answered again.
        drop(held.pop());
        tokio::time::sleep(Duration::from_millis(100)).await;
        let link = server.url(7, None);
        let path = &link[link.find(&format!("/{}", server.token)).unwrap()..];
        let (head, body) = get(&server, path, None).await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert_eq!(body, vec![1; 10]);
    }

    #[test]
    fn the_token_is_compared_whole() {
        assert_eq!(strip_token("/abc/7/video", "/abc/"), Some("7/video"));
        assert_eq!(strip_token("/abd/7/video", "/abc/"), None);
        assert_eq!(strip_token("/ab", "/abc/"), None);
        assert_eq!(strip_token("", "/abc/"), None);
    }
}
