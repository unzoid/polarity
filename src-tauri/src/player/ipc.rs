//! mpv's IPC transport: a named pipe on Windows, a Unix socket elsewhere.

#[cfg(windows)]
pub type Stream = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
pub type Stream = tokio::net::UnixStream;

/// Where this app instance's mpv in `role` listens: `mpv` the player,
/// `probe-N` autocrop's pre-roll probes.
pub fn endpoint(role: &str) -> std::io::Result<String> {
    #[cfg(windows)]
    {
        Ok(format!(r"\\.\pipe\polar-{role}-{}", std::process::id()))
    }
    #[cfg(unix)]
    {
        let path = super::runtime_dir()?.join(format!("{role}.sock"));
        // Remove any stale socket left inside our own private directory.
        let _ = std::fs::remove_file(&path);
        Ok(path.to_string_lossy().into_owned())
    }
}

/// Removes a Unix IPC socket path when dropped (no-op on Windows named pipes).
pub struct EndpointGuard(String);

impl EndpointGuard {
    pub fn new(endpoint: String) -> Self {
        Self(endpoint)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Drop for EndpointGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(unix)]
fn verify_peer_uid(stream: &tokio::net::UnixStream) -> std::io::Result<()> {
    let cred = stream.peer_cred()?;
    // SAFETY: `geteuid` is always safe and cannot fail.
    let expected = unsafe { libc::geteuid() };
    if cred.uid() != expected {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "mpv IPC peer UID mismatch"));
    }
    Ok(())
}

pub async fn connect(endpoint: &str) -> std::io::Result<Stream> {
    #[cfg(windows)]
    {
        tokio::net::windows::named_pipe::ClientOptions::new().open(endpoint)
    }
    #[cfg(unix)]
    {
        let stream = tokio::net::UnixStream::connect(endpoint).await?;
        verify_peer_uid(&stream)?;
        Ok(stream)
    }
}

#[cfg(desktop)]
#[derive(Debug, Clone)]
struct IpcEvent {
    name: String,
    entry_id: Option<u64>,
}

/// JSON-line protocol driver for headless mpv IPC, split out so framing and event matching can be
/// exercised in unit tests over in-memory streams without spawning an external binary.
#[cfg(desktop)]
struct IpcClient<R, W> {
    reader: tokio::io::BufReader<R>,
    writer: W,
    next: u64,
    events: std::collections::VecDeque<IpcEvent>,
    raw_buf: Vec<u8>,
}

#[cfg(desktop)]
impl<R: tokio::io::AsyncRead + Unpin, W: tokio::io::AsyncWrite + Unpin> IpcClient<R, W> {
    fn new(reader: R, writer: W) -> Self {
        Self {
            reader: tokio::io::BufReader::new(reader),
            writer,
            next: 0,
            events: std::collections::VecDeque::new(),
            raw_buf: Vec::with_capacity(512),
        }
    }

    async fn command(&mut self, command: serde_json::Value) -> Option<serde_json::Value> {
        use tokio::io::AsyncWriteExt;
        self.next += 1;
        let mut line = serde_json::to_vec(&serde_json::json!({ "command": command, "request_id": self.next })).ok()?;
        line.push(b'\n');
        self.writer.write_all(&line).await.ok()?;
        loop {
            let msg = self.message().await?;
            if msg.get("request_id").and_then(serde_json::Value::as_u64) == Some(self.next) {
                return (msg.get("error").and_then(serde_json::Value::as_str) == Some("success"))
                    .then(|| msg.get("data").cloned().unwrap_or(serde_json::Value::Null));
            }
        }
    }

    async fn wait_event(&mut self, mut pred: impl FnMut(&IpcEvent) -> bool) -> Option<IpcEvent> {
        loop {
            while let Some(ev) = self.events.pop_front() {
                if pred(&ev) {
                    return Some(ev);
                }
            }
            self.message().await?;
        }
    }

    async fn event(&mut self, names: &[&str]) -> Option<String> {
        self.wait_event(|ev| names.contains(&ev.name.as_str())).await.map(|ev| ev.name)
    }

    fn forget(&mut self) {
        self.events.clear();
    }

    async fn message(&mut self) -> Option<serde_json::Value> {
        use tokio::io::AsyncBufReadExt;
        loop {
            self.raw_buf.clear();
            if self.reader.read_until(b'\n', &mut self.raw_buf).await.ok()? == 0 {
                return None;
            }
            let line = String::from_utf8_lossy(&self.raw_buf);
            if let Ok(msg) = serde_json::from_str::<serde_json::Value>(&line) {
                if let Some(e) = msg.get("event").and_then(serde_json::Value::as_str) {
                    let entry_id = msg.get("playlist_entry_id").and_then(serde_json::Value::as_u64);
                    self.events.push_back(IpcEvent { name: e.to_owned(), entry_id });
                }
                return Some(msg);
            }
        }
    }

    async fn load_url(&mut self, url: &str, fields: &[String]) -> bool {
        if self.command(serde_json::json!(["set_property", "http-header-fields", fields])).await.is_none() {
            return false;
        }
        self.forget();
        let Some(data) = self.command(serde_json::json!(["loadfile", url, "replace"])).await else {
            return false;
        };
        let expected_entry = data.get("playlist_entry_id").and_then(serde_json::Value::as_u64);
        // Wait for the new file's `start-file` before accepting `end-file` so a trailing
        // `end-file` from the previous stream or an idle `stop` is never misread as failure.
        let Some(started) = self
            .wait_event(|ev| {
                ev.name == "start-file" && expected_entry.is_none_or(|id| ev.entry_id.is_none_or(|e| e == id))
            })
            .await
        else {
            return false;
        };
        let target_entry = expected_entry.or(started.entry_id);
        self.wait_event(|ev| {
            ev.name == "playback-restart"
                || (ev.name == "end-file" && target_entry.is_none_or(|id| ev.entry_id.is_none_or(|e| e == id)))
        })
        .await
        .is_some_and(|ev| ev.name == "playback-restart")
    }

    async fn seek(&mut self, to: f64, how: &str) -> Result<bool, ()> {
        self.forget();
        if self.command(serde_json::json!(["seek", to, how])).await.is_none() {
            return Ok(false);
        }
        match self.event(&["playback-restart", "end-file"]).await.as_deref() {
            Some("playback-restart") => Ok(true),
            _ => Err(()),
        }
    }
}

/// Removes a temporary screenshot directory if `HeadlessMpv::start` returns early or is cancelled.
#[cfg(desktop)]
struct DirGuard(Option<std::path::PathBuf>);

#[cfg(desktop)]
impl DirGuard {
    fn into_path(mut self) -> std::path::PathBuf {
        self.0.take().expect("dir guard already disarmed")
    }
}

#[cfg(desktop)]
impl Drop for DirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Shared headless `mpv` subprocess client used by desktop autocrop pre-roll/lookahead probes and
/// keyless scrub thumbnails: tears down the subprocess and its temp screenshot folder on drop.
#[cfg(desktop)]
pub(super) struct HeadlessMpv {
    n: u64,
    child: super::Process,
    _ipc: EndpointGuard,
    dir: std::path::PathBuf,
    ipc: IpcClient<tokio::io::ReadHalf<Stream>, tokio::io::WriteHalf<Stream>>,
    shots: u64,
}

#[cfg(desktop)]
static HEADLESS_RUNNING: std::sync::Mutex<Vec<(u64, super::Process)>> = std::sync::Mutex::new(Vec::new());

#[cfg(desktop)]
pub(super) fn kill_all_headless() {
    use crate::locks::Locked;
    for (_, child) in HEADLESS_RUNNING.locked().drain(..) {
        super::kill_process(&child);
    }
}

#[cfg(desktop)]
impl Drop for HeadlessMpv {
    fn drop(&mut self) {
        use crate::locks::Locked;
        super::kill_process(&self.child);
        HEADLESS_RUNNING.locked().retain(|(n, _)| *n != self.n);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(desktop)]
fn headless_mpv_args(pipe: &str, tail: &[&str], no_curl: bool, ca_file: Option<&std::path::Path>) -> Vec<String> {
    let base = [
        "--config=no",
        "--idle=yes",
        "--pause=yes",
        "--terminal=no",
        "--vo=null",
        "--ao=null",
        "--aid=no",
        "--sid=no",
        "--hwdec=no",
        "--cache=no",
        "--demuxer-max-bytes=8MiB",
        "--demuxer-readahead-secs=1",
        "--network-timeout=20",
        "--tls-verify=yes",
        "--ytdl=no",
        "--sub-auto=no",
        "--audio-file-auto=no",
        "--screenshot-sw=yes",
        "--screenshot-high-bit-depth=no",
        "--screenshot-tag-colorspace=no",
    ];
    let mut args: Vec<String> = Vec::with_capacity(base.len() + tail.len() + 5);
    args.push(format!("--input-ipc-server={pipe}"));
    args.extend(base.into_iter().map(str::to_owned));
    args.push(format!("--stream-lavf-o={}", super::LAVF_RECONNECT_OPTS));
    args.push(format!("--demuxer-lavf-o={}", super::LAVF_RECONNECT_OPTS));
    if no_curl {
        args.push("--curl-enabled=no".into());
    }
    args.extend(ca_file.map(|ca| format!("--tls-ca-file={}", ca.display())));
    args.extend(tail.iter().copied().map(str::to_owned));
    args
}

#[cfg(desktop)]
impl HeadlessMpv {
    /// Start a headless mpv with common silent/no-video/no-audio flags plus `extra` args.
    /// If `fallback_extra` is `Some`, a failed first launch (e.g. unsupported filter) retries with it.
    pub(super) async fn start(tag: &str, extra: &[&str], fallback_extra: Option<&[&str]>) -> Option<Self> {
        use crate::locks::Locked;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::{Arc, Mutex as StdMutex};

        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let bin = super::mpv_binary()?;
        let pipe = EndpointGuard::new(endpoint(&format!("{tag}-{n}")).ok()?);
        let dir = super::shots_dir().ok()?.join(format!("{tag}-{n}"));
        super::private_dir_builder().create(&dir).ok()?;
        let dir_guard = DirGuard(Some(dir));

        #[cfg(target_os = "macos")]
        let ca_file = polar_player::certs::macos_mpv_ca_file();
        #[cfg(not(target_os = "macos"))]
        let ca_file: Option<std::path::PathBuf> = None;
        let make_args =
            |tail: &[&str], no_curl: bool| headless_mpv_args(pipe.as_str(), tail, no_curl, ca_file.as_deref());

        let try_modern = super::try_modern_args();
        let try_no_curl = super::try_disable_curl();
        let primary_nc = make_args(extra, try_no_curl);
        let primary = if try_no_curl { make_args(extra, false) } else { primary_nc.clone() };
        let fallback = fallback_extra.map(|f| make_args(f, false));
        let (child, client) = if try_modern {
            match super::launch(&bin, &primary_nc, true, pipe.as_str()).await.ok()? {
                Some(ok) => {
                    super::note_modern_args(true);
                    if try_no_curl {
                        super::note_disable_curl(true);
                    }
                    ok
                }
                None if try_no_curl => match super::launch(&bin, &primary, true, pipe.as_str()).await.ok()? {
                    Some(ok) => {
                        super::note_disable_curl(false);
                        super::note_modern_args(true);
                        ok
                    }
                    None => {
                        let ok = super::launch(&bin, fallback.as_deref().unwrap_or(&primary), false, pipe.as_str())
                            .await
                            .ok()??;
                        if fallback.is_none() {
                            super::note_modern_args(false);
                        }
                        ok
                    }
                },
                None => {
                    let ok = super::launch(&bin, fallback.as_deref().unwrap_or(&primary), false, pipe.as_str())
                        .await
                        .ok()??;
                    if fallback.is_none() {
                        super::note_modern_args(false);
                    }
                    ok
                }
            }
        } else {
            match super::launch(&bin, &primary, false, pipe.as_str()).await.ok()? {
                Some(ok) => ok,
                None => super::launch(&bin, fallback.as_deref()?, false, pipe.as_str()).await.ok()??,
            }
        };
        let (reader, writer) = tokio::io::split(client);
        let child: super::Process = Arc::new(StdMutex::new(child));
        HEADLESS_RUNNING.locked().push((n, child.clone()));
        Some(Self { n, child, _ipc: pipe, dir: dir_guard.into_path(), ipc: IpcClient::new(reader, writer), shots: 0 })
    }

    pub(super) async fn command(&mut self, command: serde_json::Value) -> Option<serde_json::Value> {
        self.ipc.command(command).await
    }

    pub(super) async fn load_url(&mut self, url: &str, fields: &[String]) -> bool {
        self.ipc.load_url(url, fields).await
    }

    pub(super) async fn seek(&mut self, to: f64, how: &str) -> Result<bool, ()> {
        self.ipc.seek(to, how).await
    }

    pub(super) async fn screenshot(&mut self, ext: &str) -> Option<Vec<u8>> {
        self.shots += 1;
        let path = self.dir.join(format!("{}.{ext}", self.shots));
        self.command(serde_json::json!(["screenshot-to-file", path.to_string_lossy(), "video"])).await?;
        let bytes = tokio::fs::read(&path).await.ok();
        let _ = tokio::fs::remove_file(&path).await;
        bytes.filter(|b| !b.is_empty())
    }
}

#[cfg(all(test, desktop))]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    #[test]
    fn headless_mpv_args_pass_system_ca_file() {
        let ca = std::path::Path::new("/etc/ssl/cert.pem");
        let with_ca = headless_mpv_args("pipe", &["--frames=1"], true, Some(ca));
        assert!(with_ca.iter().any(|a| a == "--tls-ca-file=/etc/ssl/cert.pem"));
        assert!(with_ca.iter().any(|a| a == "--curl-enabled=no"));
        assert_eq!(with_ca.last().map(String::as_str), Some("--frames=1"));
        let without = headless_mpv_args("pipe", &[], false, None);
        assert!(!without.iter().any(|a| a.starts_with("--tls-ca-file=")));
    }

    #[tokio::test]
    async fn headless_message_survives_invalid_utf8_bytes() {
        let (client_io, server_io) = tokio::io::duplex(4096);
        let (cr, cw) = tokio::io::split(client_io);
        let mut ipc = IpcClient::new(cr, cw);

        let server = tokio::spawn(async move {
            let (sr, mut sw) = tokio::io::split(server_io);
            let mut sr = BufReader::new(sr);
            let mut req = String::new();
            sr.read_line(&mut req).await.unwrap();
            // Emit an event containing raw invalid UTF-8 bytes before the reply.
            let mut bad = br#"{"event":"property-change","name":"media-title","data":""#.to_vec();
            bad.extend_from_slice(&[0xff, 0xfe, b'!']);
            bad.extend_from_slice(b"\"}\n");
            sw.write_all(&bad).await.unwrap();
            sw.write_all(b"{\"request_id\":1,\"error\":\"success\",\"data\":42}\n").await.unwrap();
        });

        let val = ipc.command(serde_json::json!(["get_property", "time-pos"])).await;
        assert_eq!(val, Some(serde_json::json!(42)));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn load_url_ignores_stale_end_file_before_start_file() {
        let (client_io, server_io) = tokio::io::duplex(4096);
        let (cr, cw) = tokio::io::split(client_io);
        let mut ipc = IpcClient::new(cr, cw);

        let server = tokio::spawn(async move {
            let (sr, mut sw) = tokio::io::split(server_io);
            let mut sr = BufReader::new(sr);
            let mut line = String::new();
            // 1. set_property http-header-fields
            sr.read_line(&mut line).await.unwrap();
            sw.write_all(b"{\"request_id\":1,\"error\":\"success\"}\n").await.unwrap();
            line.clear();
            // 2. loadfile replace
            sr.read_line(&mut line).await.unwrap();
            // Trailing end-file from Episode 1 arrives right after loadfile reply.
            sw.write_all(b"{\"request_id\":2,\"error\":\"success\",\"data\":{\"playlist_entry_id\":2}}\n")
                .await
                .unwrap();
            sw.write_all(b"{\"event\":\"end-file\",\"reason\":\"stop\",\"playlist_entry_id\":1}\n").await.unwrap();
            sw.write_all(b"{\"event\":\"start-file\",\"playlist_entry_id\":2}\n").await.unwrap();
            sw.write_all(b"{\"event\":\"playback-restart\"}\n").await.unwrap();
        });

        assert!(ipc.load_url("https://media.example.invalid/ep2.mkv", &[]).await);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn load_url_fails_when_new_entry_ends_after_start_file() {
        let (client_io, server_io) = tokio::io::duplex(4096);
        let (cr, cw) = tokio::io::split(client_io);
        let mut ipc = IpcClient::new(cr, cw);

        let server = tokio::spawn(async move {
            let (sr, mut sw) = tokio::io::split(server_io);
            let mut sr = BufReader::new(sr);
            let mut line = String::new();
            sr.read_line(&mut line).await.unwrap();
            sw.write_all(b"{\"request_id\":1,\"error\":\"success\"}\n").await.unwrap();
            line.clear();
            sr.read_line(&mut line).await.unwrap();
            // Old end-file arrives even BEFORE the request_id reply, then new entry fails.
            sw.write_all(b"{\"event\":\"end-file\",\"reason\":\"stop\",\"playlist_entry_id\":1}\n").await.unwrap();
            sw.write_all(b"{\"request_id\":2,\"error\":\"success\",\"data\":{\"playlist_entry_id\":2}}\n")
                .await
                .unwrap();
            sw.write_all(b"{\"event\":\"start-file\",\"playlist_entry_id\":2}\n").await.unwrap();
            sw.write_all(b"{\"event\":\"end-file\",\"reason\":\"error\",\"playlist_entry_id\":2}\n").await.unwrap();
        });

        assert!(!ipc.load_url("https://media.example.invalid/broken.mkv", &[]).await);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn load_url_works_with_older_mpv_omitting_playlist_entry_id_from_reply() {
        let (client_io, server_io) = tokio::io::duplex(4096);
        let (cr, cw) = tokio::io::split(client_io);
        let mut ipc = IpcClient::new(cr, cw);

        let server = tokio::spawn(async move {
            let (sr, mut sw) = tokio::io::split(server_io);
            let mut sr = BufReader::new(sr);
            let mut line = String::new();
            sr.read_line(&mut line).await.unwrap();
            sw.write_all(b"{\"request_id\":1,\"error\":\"success\"}\n").await.unwrap();
            line.clear();
            sr.read_line(&mut line).await.unwrap();
            // Older mpv replies `data: null` (no playlist_entry_id in reply), then emits stale end-file
            // before start-file and playback-restart.
            sw.write_all(b"{\"request_id\":2,\"error\":\"success\",\"data\":null}\n").await.unwrap();
            sw.write_all(b"{\"event\":\"end-file\",\"reason\":\"stop\",\"playlist_entry_id\":1}\n").await.unwrap();
            sw.write_all(b"{\"event\":\"start-file\",\"playlist_entry_id\":2}\n").await.unwrap();
            sw.write_all(b"{\"event\":\"playback-restart\"}\n").await.unwrap();
        });

        assert!(ipc.load_url("https://media.example.invalid/ep2.mkv", &[]).await);
        server.await.unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn connect_verifies_same_uid_on_private_unix_socket() {
        let ep = endpoint("test-uid").expect("private endpoint");
        let _guard = EndpointGuard::new(ep.clone());
        let listener = tokio::net::UnixListener::bind(&ep).expect("bind unix socket");
        let accept = tokio::spawn(async move { listener.accept().await });
        let client = connect(&ep).await.expect("same-uid connect succeeds");
        drop(client);
        let _ = accept.await.unwrap().expect("accept");
    }
}
