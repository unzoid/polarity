//! mpv's IPC transport: a named pipe on Windows, a Unix socket elsewhere.

#[cfg(windows)]
pub type Stream = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
pub type Stream = tokio::net::UnixStream;

/// Where this app instance's mpv in `role` listens: `mpv` the player,
/// `probe-N` autocrop's pre-roll probes.
pub fn endpoint(role: &str) -> String {
    #[cfg(windows)]
    {
        format!(r"\\.\pipe\polar-{role}-{}", std::process::id())
    }
    #[cfg(unix)]
    {
        let path = super::scratch_dir().join(format!("polar-{role}-{}.sock", std::process::id()));
        // A socket left by an earlier run with this pid would refuse mpv's bind.
        let _ = std::fs::remove_file(&path);
        path.to_string_lossy().into_owned()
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

pub async fn connect(endpoint: &str) -> std::io::Result<Stream> {
    #[cfg(windows)]
    {
        tokio::net::windows::named_pipe::ClientOptions::new().open(endpoint)
    }
    #[cfg(unix)]
    {
        tokio::net::UnixStream::connect(endpoint).await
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
    reader: tokio::io::BufReader<tokio::io::ReadHalf<Stream>>,
    writer: tokio::io::WriteHalf<Stream>,
    next: u64,
    shots: u64,
    events: Vec<String>,
    line_buf: String,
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
        let pipe = EndpointGuard::new(endpoint(&format!("{tag}-{n}")));
        let dir = super::shots_dir().join(format!("{tag}-{n}"));
        std::fs::create_dir_all(&dir).ok()?;

        let make_args = |tail: &[&str], no_curl: bool| -> Vec<String> {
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
            let mut args: Vec<String> = Vec::with_capacity(base.len() + tail.len() + 4);
            args.push(format!("--input-ipc-server={}", pipe.as_str()));
            args.extend(base.into_iter().map(str::to_owned));
            args.push(format!("--stream-lavf-o={}", super::LAVF_RECONNECT_OPTS));
            args.push(format!("--demuxer-lavf-o={}", super::LAVF_RECONNECT_OPTS));
            if no_curl {
                args.push("--curl-enabled=no".into());
            }
            args.extend(tail.iter().copied().map(str::to_owned));
            args
        };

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
        Some(Self {
            n,
            child,
            _ipc: pipe,
            dir,
            reader: tokio::io::BufReader::new(reader),
            writer,
            next: 0,
            shots: 0,
            events: Vec::new(),
            line_buf: String::with_capacity(512),
        })
    }

    pub(super) async fn command(&mut self, command: serde_json::Value) -> Option<serde_json::Value> {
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

    pub(super) async fn event(&mut self, names: &[&str]) -> Option<String> {
        loop {
            if let Some(e) = self.events.iter().find(|e| names.contains(&e.as_str())) {
                return Some(e.clone());
            }
            self.message().await?;
        }
    }

    pub(super) fn forget(&mut self) {
        self.events.clear();
    }

    async fn message(&mut self) -> Option<serde_json::Value> {
        use tokio::io::AsyncBufReadExt;
        loop {
            self.line_buf.clear();
            if self.reader.read_line(&mut self.line_buf).await.ok()? == 0 {
                return None;
            }
            if let Ok(msg) = serde_json::from_str::<serde_json::Value>(&self.line_buf) {
                if let Some(e) = msg.get("event").and_then(serde_json::Value::as_str) {
                    self.events.push(e.to_owned());
                }
                return Some(msg);
            }
        }
    }

    pub(super) async fn load_url(&mut self, url: &str, fields: &[String]) -> bool {
        if self.command(serde_json::json!(["set_property", "http-header-fields", fields])).await.is_none() {
            return false;
        }
        self.forget();
        if self.command(serde_json::json!(["loadfile", url, "replace"])).await.is_none() {
            return false;
        }
        self.event(&["playback-restart", "end-file"]).await.as_deref() == Some("playback-restart")
    }

    pub(super) async fn seek(&mut self, to: f64, how: &str) -> Result<bool, ()> {
        self.forget();
        if self.command(serde_json::json!(["seek", to, how])).await.is_none() {
            return Ok(false);
        }
        match self.event(&["playback-restart", "end-file"]).await.as_deref() {
            Some("playback-restart") => Ok(true),
            _ => Err(()),
        }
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
