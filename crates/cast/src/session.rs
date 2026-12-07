//! One Google Cast session: TLS to the TV, Default Media Receiver launch, media load, and controls.
//!
//! Cast TVs present self-signed (often X.509 v1) certificates with no trusted CA, so certificate
//! and handshake signature verification are intentionally bypassed.

use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, WriteHalf};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::MissedTickBehavior;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::crypto::{ring, CryptoProvider};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme};
use tokio_rustls::TlsConnector;

use crate::frame::{CastMessage, MAX_FRAME};
use crate::messages::{self as m, App, Incoming, Load};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const HEARTBEAT: Duration = Duration::from_secs(5);
const SILENCE: Duration = Duration::from_secs(20);
/// How often the position is asked for while playing (the TV pushes state changes, and the UI
/// interpolates position between polls).
const POLL: Duration = Duration::from_secs(5);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlayState {
    Loading,
    Playing,
    Paused,
    Buffering,
    Idle,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: PlayState,
    pub position: f64,
    pub duration: Option<f64>,
    pub volume: Option<f64>,
    pub muted: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Status(Status),
    Failed(String),
    Ended(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Play,
    Pause,
    Seek(f64),
    Volume(f64),
    Mute(bool),
    Stop,
}

pub struct Session {
    commands: mpsc::UnboundedSender<Command>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Session {
    pub async fn start(addr: SocketAddr, load: Load, events: mpsc::UnboundedSender<Event>) -> Result<Session, String> {
        Ok(Self::over(connect(addr).await?, load, events))
    }

    fn over<S: AsyncRead + AsyncWrite + Send + 'static>(
        stream: S,
        load: Load,
        events: mpsc::UnboundedSender<Event>,
    ) -> Session {
        let (commands, rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(run(stream, load, rx, events));
        Session { commands, task: Some(task) }
    }

    pub fn send(&self, c: Command) -> bool {
        self.commands.send(c).is_ok()
    }

    /// Sends `Command::Stop` and waits (briefly bounded) for the session task to flush
    /// `STOP` + `CLOSE` to the TV before returning.
    pub async fn stop(mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(task) = self.task.take() {
            let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.task.is_some() {
            let _ = self.commands.send(Command::Stop);
        }
    }
}

#[derive(Debug)]
struct TvCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for TvCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn tls_config() -> Result<Arc<ClientConfig>, String> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let provider = Arc::new(ring::default_provider());
            let config = ClientConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(TvCertificate(provider)))
                .with_no_client_auth();
            Ok(Arc::new(config))
        })
        .clone()
}

async fn connect(addr: SocketAddr) -> Result<TlsStream<TcpStream>, String> {
    let config = tls_config()?;
    // Enforce CONNECT_TIMEOUT across both TCP connect and TLS handshake so a silent TV can never hang forever.
    tokio::time::timeout(CONNECT_TIMEOUT, async move {
        let tcp = TcpStream::connect(addr).await.map_err(|e| format!("couldn't reach the TV: {e}"))?;
        let _ = tcp.set_nodelay(true);
        TlsConnector::from(config)
            .connect(ServerName::IpAddress(addr.ip().into()), tcp)
            .await
            .map_err(|e| format!("couldn't connect to the TV: {e}"))
    })
    .await
    .map_err(|_| "the TV didn't answer".to_string())?
}

async fn read_frame_into<R: AsyncRead + Unpin>(r: &mut R, body: &mut Vec<u8>) -> Option<Result<CastMessage, String>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await.ok()?;
    let n = u32::from_be_bytes(len) as usize;
    if n > MAX_FRAME {
        return None;
    }
    body.resize(n, 0);
    r.read_exact(body).await.ok()?;
    Some(CastMessage::decode(body))
}

async fn read_frames<R: AsyncRead + Unpin>(r: R, to: mpsc::UnboundedSender<CastMessage>) {
    let mut r = BufReader::with_capacity(8 * 1024, r);
    let mut body = Vec::with_capacity(1024);
    while let Some(res) = read_frame_into(&mut r, &mut body).await {
        match res {
            Ok(msg) => {
                if to.send(msg).is_err() {
                    return;
                }
            }
            Err(e) => tracing::debug!("cast: unreadable frame: {e}"),
        }
    }
}

struct Writer<S> {
    w: WriteHalf<S>,
    request: u64,
    buf: Vec<u8>,
}

impl<S: AsyncWrite> Writer<S> {
    fn next(&mut self) -> u64 {
        self.request += 1;
        self.request
    }
    async fn send(&mut self, to: &str, namespace: &str, payload: Value) -> Result<(), String> {
        let msg = CastMessage {
            source: m::SENDER_ID.into(),
            destination: to.into(),
            namespace: namespace.into(),
            payload: payload.to_string(),
        };
        self.buf.clear();
        msg.encode_into(&mut self.buf);
        self.w.write_all(&self.buf).await.map_err(|e| e.to_string())
    }
    /// Write two frames in one TLS record/syscall (e.g. `CONNECT` + `LAUNCH` or `CONNECT` + `LOAD`).
    async fn send_pair(&mut self, first: (&str, &str, Value), second: (&str, &str, Value)) -> Result<(), String> {
        self.buf.clear();
        for (to, namespace, payload) in [first, second] {
            let msg = CastMessage {
                source: m::SENDER_ID.into(),
                destination: to.into(),
                namespace: namespace.into(),
                payload: payload.to_string(),
            };
            msg.encode_into(&mut self.buf);
        }
        self.w.write_all(&self.buf).await.map_err(|e| e.to_string())
    }
    async fn flush(&mut self) -> Result<(), String> {
        self.w.flush().await.map_err(|e| e.to_string())
    }
}

async fn run<S: AsyncRead + AsyncWrite + Send + 'static>(
    stream: S,
    load: Load,
    mut commands: mpsc::UnboundedReceiver<Command>,
    events: mpsc::UnboundedSender<Event>,
) {
    let (r, w) = tokio::io::split(stream);
    let (frames_tx, mut frames) = mpsc::unbounded_channel();
    let reader = tokio::spawn(read_frames(r, frames_tx));
    let mut out = Writer { w, request: 0, buf: Vec::with_capacity(512) };
    if let Some(e) = drive(&mut out, &load, &mut commands, &mut frames, &events).await {
        let _ = events.send(e);
    }
    reader.abort();
}

async fn drive<S: AsyncWrite>(
    out: &mut Writer<S>,
    load: &Load,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    frames: &mut mpsc::UnboundedReceiver<CastMessage>,
    events: &mpsc::UnboundedSender<Event>,
) -> Option<Event> {
    let failed = |why: String| Some(Event::Failed(why));
    let lost = |e: String| failed(format!("lost the TV: {e}"));
    let r = out.next();
    if let Err(e) = out
        .send_pair((m::RECEIVER_ID, m::NS_CONNECTION, m::connect()), (m::RECEIVER_ID, m::NS_RECEIVER, m::launch(r)))
        .await
    {
        return lost(e);
    }
    let mut status =
        Status { state: PlayState::Loading, position: load.start, duration: None, volume: None, muted: None };
    let _ = events.send(Event::Status(status.clone()));
    let (mut app, mut media, mut load_request): (Option<App>, Option<i64>, Option<u64>) = (None, None, None);
    let now = tokio::time::Instant::now();
    let mut heartbeat = tokio::time::interval_at(now + HEARTBEAT, HEARTBEAT);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut poll = tokio::time::interval_at(now + POLL, POLL);
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let launch_deadline = tokio::time::sleep(LAUNCH_TIMEOUT);
    tokio::pin!(launch_deadline);
    let mut heard = now;
    let mut deferred_cmd: Option<Command> = None;

    loop {
        if let Some(cmd) = deferred_cmd.take() {
            if let Some(ended) = apply_command(cmd, out, &app, media).await {
                return ended;
            }
            continue;
        }
        tokio::select! {
            msg = frames.recv() => {
                let Some(msg) = msg else { return failed("lost the TV".into()) };
                heard = tokio::time::Instant::now();
                match m::parse(&msg.namespace, &msg.payload) {
                    Incoming::Ping => { let _ = out.send(&msg.source, m::NS_HEARTBEAT, m::pong()).await; }
                    Incoming::Receiver { app: running, volume, muted } => {
                        let prev = status.clone();
                        status.volume = volume.or(status.volume);
                        status.muted = muted.or(status.muted);
                        match (&app, running) {
                            (None, Some(a)) => {
                                let r = out.next();
                                if let Err(e) = out
                                    .send_pair(
                                        (&a.transport, m::NS_CONNECTION, m::connect()),
                                        (&a.transport, m::NS_MEDIA, m::load(r, load)),
                                    )
                                    .await
                                {
                                    return lost(e);
                                }
                                load_request = Some(r);
                                app = Some(a);
                            }
                            (Some(_), None) => return Some(Event::Ended("stopped")),
                            _ => {}
                        }
                        if status != prev {
                            let _ = events.send(Event::Status(status.clone()));
                        }
                    }
                    Incoming::Media(Some(ms)) => {
                        let next_state = match ms.player.as_str() {
                            "PLAYING" => PlayState::Playing,
                            "PAUSED" => PlayState::Paused,
                            "BUFFERING" => PlayState::Buffering,
                            _ => PlayState::Idle,
                        };
                        let matches_load = load_request.is_some() && ms.request_id == load_request;
                        let mut session_switched = false;
                        match media {
                            None => {
                                if app.is_none()
                                    || (!matches_load && (load_request.is_some() || next_state == PlayState::Idle))
                                {
                                    // While awaiting our own LOAD reply, ignore non-matching unsolicited
                                    // MEDIA_STATUS frames (including PLAYING/PAUSED/BUFFERING/IDLE from a
                                    // previous video on a reused receiver) so we never latch an old session.
                                    continue;
                                }
                                media = Some(ms.session);
                                session_switched = true;
                            }
                            Some(active) if ms.session != active => {
                                if matches_load {
                                    media = Some(ms.session);
                                    session_switched = true;
                                } else {
                                    // Ignore stale MEDIA_STATUS frames belonging to a different mediaSessionId.
                                    continue;
                                }
                            }
                            Some(_) => {}
                        }
                        if matches_load {
                            load_request = None;
                        }
                        status.state = next_state;
                        status.position = ms.position;
                        status.duration = if session_switched { ms.duration } else { ms.duration.or(status.duration) };
                        // Receiver just reported fresh state: delay the next poll by a full interval.
                        poll.reset();
                        let _ = events.send(Event::Status(status.clone()));
                        if status.state == PlayState::Idle {
                            match ms.idle_reason.as_deref() {
                                Some("FINISHED") => return Some(Event::Ended("finished")),
                                Some("ERROR") => return failed("The TV couldn't play this file.".into()),
                                Some(_) => return Some(Event::Ended("stopped")),
                                None => {}
                            }
                        }
                    }
                    Incoming::LoadFailed { request_id, cancelled } => {
                        let matches_our_load = match (load_request, request_id) {
                            (Some(expected), Some(got)) => expected == got,
                            (Some(_), None) => !cancelled,
                            (None, _) => false,
                        };
                        if matches_our_load {
                            return failed("The TV couldn't play this file.".into());
                        }
                    }
                    Incoming::Refused(why) if media.is_none() => return failed(format!("The TV said no: {why}")),
                    Incoming::Refused(why) => tracing::debug!("cast: refused: {why}"),
                    Incoming::Closed if app.as_ref().is_some_and(|a| a.transport == msg.source) || msg.source == m::RECEIVER_ID => {
                        return Some(Event::Ended("stopped"));
                    }
                    Incoming::Media(None) | Incoming::Closed | Incoming::Other => {}
                }
            }
            command = commands.recv() => {
                let mut command = command.unwrap_or(Command::Stop);
                // Coalesce bursty slider drags (`Volume` / `Seek`) so only the latest value goes on the wire.
                if matches!(command, Command::Volume(_) | Command::Seek(_)) {
                    while let Ok(next) = commands.try_recv() {
                        match (&command, next) {
                            (Command::Volume(_), Command::Volume(_)) | (Command::Seek(_), Command::Seek(_)) => {
                                command = next;
                            }
                            (_, other) => {
                                deferred_cmd = Some(other);
                                break;
                            }
                        }
                    }
                }
                if let Some(ended) = apply_command(command, out, &app, media).await {
                    return ended;
                }
            }
            _ = heartbeat.tick() => {
                if heard.elapsed() > SILENCE || out.send(m::RECEIVER_ID, m::NS_HEARTBEAT, m::ping()).await.is_err() {
                    return failed("lost the TV".into());
                }
            }
            _ = poll.tick(), if status.state == PlayState::Playing => {
                if let Some(a) = &app {
                    let r = out.next();
                    let _ = out.send(&a.transport, m::NS_MEDIA, m::media_status(r)).await;
                }
            }
            _ = &mut launch_deadline, if media.is_none() => {
                return failed("The TV didn't start playing.".into());
            }
        }
    }
}

/// Execute one sender command; returns `Some(event_opt)` when the session should terminate.
async fn apply_command<S: AsyncWrite>(
    command: Command,
    out: &mut Writer<S>,
    app: &Option<App>,
    media: Option<i64>,
) -> Option<Option<Event>> {
    let r = out.next();
    let sent = match (command, app, media) {
        (Command::Stop, _, _) => {
            if let Some(a) = app {
                let _ = out.send(m::RECEIVER_ID, m::NS_RECEIVER, m::stop_app(r, &a.session)).await;
            }
            let _ = out.send(m::RECEIVER_ID, m::NS_CONNECTION, m::close()).await;
            let _ = out.flush().await;
            return Some(None);
        }
        (Command::Volume(level), _, _) => out.send(m::RECEIVER_ID, m::NS_RECEIVER, m::set_volume(r, level)).await,
        (Command::Mute(on), _, _) => out.send(m::RECEIVER_ID, m::NS_RECEIVER, m::set_muted(r, on)).await,
        (Command::Play, Some(a), Some(s)) => out.send(&a.transport, m::NS_MEDIA, m::media(r, "PLAY", s)).await,
        (Command::Pause, Some(a), Some(s)) => out.send(&a.transport, m::NS_MEDIA, m::media(r, "PAUSE", s)).await,
        (Command::Seek(at), Some(a), Some(s)) => out.send(&a.transport, m::NS_MEDIA, m::seek(r, s, at)).await,
        // Not loaded yet: nothing to play, pause or seek.
        _ => Ok(()),
    };
    if let Err(e) = sent {
        return Some(Some(Event::Failed(format!("lost the TV: {e}"))));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::DuplexStream;

    struct FakeTv {
        r: tokio::io::ReadHalf<DuplexStream>,
        w: WriteHalf<DuplexStream>,
    }

    impl FakeTv {
        async fn expect(&mut self, kind: &str) -> (CastMessage, Value) {
            let mut buf = Vec::new();
            loop {
                let msg = read_frame_into(&mut self.r, &mut buf).await.unwrap().unwrap();
                let v: Value = serde_json::from_str(&msg.payload).unwrap();
                if v["type"] == "PING" || v["type"] == "GET_STATUS" {
                    continue;
                }
                assert_eq!(v["type"], kind, "{v}");
                return (msg, v);
            }
        }
        async fn say(&mut self, from: &str, namespace: &str, payload: Value) {
            let msg = CastMessage {
                source: from.into(),
                destination: m::SENDER_ID.into(),
                namespace: namespace.into(),
                payload: payload.to_string(),
            };
            self.w.write_all(&msg.encode()).await.unwrap();
        }
        async fn boot(&mut self, volume: Option<Value>) -> Value {
            let (to, _) = self.expect("CONNECT").await;
            assert_eq!(to.destination, m::RECEIVER_ID);
            let (_, launch) = self.expect("LAUNCH").await;
            assert_eq!(launch["appId"], m::DEFAULT_RECEIVER);
            let mut status =
                json!({ "applications": [{ "appId": m::DEFAULT_RECEIVER, "sessionId": "S", "transportId": "T" }] });
            if let Some(v) = volume {
                status["volume"] = v;
            }
            self.say(m::RECEIVER_ID, m::NS_RECEIVER, json!({ "type": "RECEIVER_STATUS", "status": status })).await;
            let (to, _) = self.expect("CONNECT").await;
            assert_eq!(to.destination, "T");
            self.expect("LOAD").await.1
        }
        async fn media(&mut self, state: &str, at: f64, idle: Option<&str>) {
            let mut s =
                json!({ "mediaSessionId": 7, "playerState": state, "currentTime": at, "media": { "duration": 600.0 } });
            if let Some(reason) = idle {
                s["idleReason"] = json!(reason);
            }
            self.say("T", m::NS_MEDIA, json!({ "type": "MEDIA_STATUS", "status": [s] })).await;
        }
        async fn media_reply(&mut self, request_id: u64, state: &str, at: f64, idle: Option<&str>) {
            let mut s =
                json!({ "mediaSessionId": 7, "playerState": state, "currentTime": at, "media": { "duration": 600.0 } });
            if let Some(reason) = idle {
                s["idleReason"] = json!(reason);
            }
            self.say("T", m::NS_MEDIA, json!({ "type": "MEDIA_STATUS", "requestId": request_id, "status": [s] })).await;
        }
    }

    fn cast() -> (Session, FakeTv, mpsc::UnboundedReceiver<Event>) {
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        let (tx, rx) = mpsc::unbounded_channel();
        let load = Load {
            url: "https://media.example.com/film.mp4".into(),
            title: "A Film".into(),
            subtitle: String::new(),
            image: None,
            start: 30.0,
        };
        let (r, w) = tokio::io::split(theirs);
        (Session::over(ours, load, tx), FakeTv { r, w }, rx)
    }

    async fn status(events: &mut mpsc::UnboundedReceiver<Event>) -> Status {
        match events.recv().await.unwrap() {
            Event::Status(s) => s,
            other => panic!("{other:?}"),
        }
    }

    async fn terminal(events: &mut mpsc::UnboundedReceiver<Event>) -> Event {
        loop {
            match events.recv().await.unwrap() {
                Event::Status(_) => continue,
                other => return other,
            }
        }
    }

    #[tokio::test]
    async fn launches_loads_controls_and_stops() {
        let (session, mut tv, mut events) = cast();
        let load = tv.boot(Some(json!({ "level": 0.5, "muted": false }))).await;
        let load_req = load["requestId"].as_u64().unwrap();
        assert_eq!(status(&mut events).await.state, PlayState::Loading);
        assert_eq!(
            (load["media"]["contentId"].as_str(), load["currentTime"].as_f64()),
            (Some("https://media.example.com/film.mp4"), Some(30.0))
        );
        assert_eq!(status(&mut events).await.volume, Some(0.5));
        tv.media_reply(load_req, "PLAYING", 30.5, None).await;
        let playing = status(&mut events).await;
        assert_eq!((playing.state, playing.position, playing.duration), (PlayState::Playing, 30.5, Some(600.0)));
        assert!(session.send(Command::Pause));
        assert_eq!(tv.expect("PAUSE").await.1["mediaSessionId"], 7);
        assert!(session.send(Command::Seek(90.0)));
        assert_eq!(tv.expect("SEEK").await.1["currentTime"], 90.0);
        tv.say(m::RECEIVER_ID, m::NS_HEARTBEAT, json!({ "type": "PING" })).await;
        tv.expect("PONG").await;
        drop(session);
        assert_eq!(tv.expect("STOP").await.1["sessionId"], "S");
    }

    #[tokio::test]
    async fn a_file_the_tv_cant_play_is_said_and_the_end_is_heard() {
        let (_session, mut tv, mut events) = cast();
        tv.boot(None).await;
        tv.say("T", m::NS_MEDIA, json!({ "type": "LOAD_FAILED", "requestId": 2 })).await;
        assert!(matches!(terminal(&mut events).await, Event::Failed(why) if why.contains("couldn't play")));

        let (_s, mut tv, mut events) = cast();
        let load = tv.boot(None).await;
        let load_req = load["requestId"].as_u64().unwrap();
        tv.media_reply(load_req, "PLAYING", 30.0, None).await;
        tv.media("IDLE", 600.0, Some("FINISHED")).await;
        assert_eq!(terminal(&mut events).await, Event::Ended("finished"));
    }

    #[tokio::test]
    async fn ignores_stale_idle_and_mismatched_media_session_on_reuse() {
        let (_session, mut tv, mut events) = cast();
        let load = tv.boot(None).await;
        let load_req = load["requestId"].as_u64().unwrap();
        assert_eq!(status(&mut events).await.state, PlayState::Loading);

        // Stale IDLE from a previously playing video before our LOAD starts must be ignored.
        tv.say(
            "T",
            m::NS_MEDIA,
            json!({
                "type": "MEDIA_STATUS",
                "requestId": 0,
                "status": [{ "mediaSessionId": 5, "playerState": "IDLE", "idleReason": "INTERRUPTED", "currentTime": 120.0 }]
            }),
        )
        .await;

        // Our own LOAD enters BUFFERING with mediaSessionId 7.
        tv.say(
            "T",
            m::NS_MEDIA,
            json!({
                "type": "MEDIA_STATUS",
                "requestId": load_req,
                "status": [{ "mediaSessionId": 7, "playerState": "BUFFERING", "currentTime": 30.0, "media": { "duration": 600.0 } }]
            }),
        )
        .await;
        assert_eq!(status(&mut events).await.state, PlayState::Buffering);

        // A late IDLE for old mediaSessionId 5 must also be ignored.
        tv.say(
            "T",
            m::NS_MEDIA,
            json!({
                "type": "MEDIA_STATUS",
                "requestId": 0,
                "status": [{ "mediaSessionId": 5, "playerState": "IDLE", "idleReason": "CANCELLED", "currentTime": 0.0 }]
            }),
        )
        .await;

        tv.media("PLAYING", 31.0, None).await;
        assert_eq!(status(&mut events).await.state, PlayState::Playing);
        tv.media("IDLE", 600.0, Some("FINISHED")).await;
        assert_eq!(terminal(&mut events).await, Event::Ended("finished"));
    }

    #[tokio::test]
    async fn async_stop_flushes_stop_and_close_before_returning() {
        let (session, mut tv, mut events) = cast();
        let load = tv.boot(None).await;
        let load_req = load["requestId"].as_u64().unwrap();
        assert_eq!(status(&mut events).await.state, PlayState::Loading);
        tv.media_reply(load_req, "PLAYING", 30.0, None).await;
        assert_eq!(status(&mut events).await.state, PlayState::Playing);

        session.stop().await;
        assert_eq!(tv.expect("STOP").await.1["sessionId"], "S");
        tv.expect("CLOSE").await;
    }

    #[tokio::test]
    async fn ignores_unsolicited_playing_and_mismatched_load_failures_while_awaiting_load() {
        let (_session, mut tv, mut events) = cast();
        let load = tv.boot(None).await;
        let load_req = load["requestId"].as_u64().unwrap();
        assert_eq!(status(&mut events).await.state, PlayState::Loading);

        // Unsolicited PLAYING / PAUSED / BUFFERING / IDLE from a previous video (mediaSessionId 5)
        // must NOT latch media or leak duration while awaiting our LOAD reply.
        tv.say(
            "T",
            m::NS_MEDIA,
            json!({
                "type": "MEDIA_STATUS",
                "requestId": 0,
                "status": [{ "mediaSessionId": 5, "playerState": "PLAYING", "currentTime": 120.0, "media": { "duration": 999.0 } }]
            }),
        )
        .await;
        tv.say(
            "T",
            m::NS_MEDIA,
            json!({
                "type": "MEDIA_STATUS",
                "requestId": 0,
                "status": [{ "mediaSessionId": 5, "playerState": "IDLE", "idleReason": "INTERRUPTED", "currentTime": 120.0 }]
            }),
        )
        .await;
        // Stale LOAD_CANCELLED / LOAD_FAILED from another requestId (or unsolicited LOAD_CANCELLED) must be ignored.
        tv.say("T", m::NS_MEDIA, json!({ "type": "LOAD_CANCELLED", "requestId": load_req + 99 })).await;
        tv.say("T", m::NS_MEDIA, json!({ "type": "LOAD_CANCELLED", "requestId": 0 })).await;
        tv.say("T", m::NS_MEDIA, json!({ "type": "LOAD_FAILED", "requestId": load_req + 99 })).await;

        // Our LOAD reply arrives with mediaSessionId 7 and no duration yet: duration must be None (not 999.0).
        tv.say(
            "T",
            m::NS_MEDIA,
            json!({
                "type": "MEDIA_STATUS",
                "requestId": load_req,
                "status": [{ "mediaSessionId": 7, "playerState": "BUFFERING", "currentTime": 30.0 }]
            }),
        )
        .await;
        let st = status(&mut events).await;
        assert_eq!((st.state, st.position, st.duration), (PlayState::Buffering, 30.0, None));

        // A late LOAD_FAILED after our LOAD already succeeded must not kill playback.
        tv.say("T", m::NS_MEDIA, json!({ "type": "LOAD_FAILED", "requestId": load_req + 99 })).await;
        tv.media("PLAYING", 31.0, None).await;
        let st2 = status(&mut events).await;
        assert_eq!((st2.state, st2.duration), (PlayState::Playing, Some(600.0)));
        tv.media("IDLE", 600.0, Some("FINISHED")).await;
        assert_eq!(terminal(&mut events).await, Event::Ended("finished"));

        // Matching LOAD_CANCELLED for our pending LOAD must still fail cleanly.
        let (_s2, mut tv2, mut ev2) = cast();
        let load2 = tv2.boot(None).await;
        let load2_req = load2["requestId"].as_u64().unwrap();
        tv2.say("T", m::NS_MEDIA, json!({ "type": "LOAD_CANCELLED", "requestId": load2_req })).await;
        assert!(matches!(terminal(&mut ev2).await, Event::Failed(why) if why.contains("couldn't play")));
    }

    #[tokio::test]
    async fn burst_volume_and_seek_commands_coalesce_preserving_following_commands() {
        let (session, mut tv, _events) = cast();
        tv.expect("CONNECT").await;
        tv.expect("LAUNCH").await;
        let app = json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": m::DEFAULT_RECEIVER, "sessionId": "S", "transportId": "T" }] } });
        tv.say(m::RECEIVER_ID, m::NS_RECEIVER, app).await;
        tv.expect("CONNECT").await;
        let load = tv.expect("LOAD").await.1;
        let load_req = load["requestId"].as_u64().unwrap();
        tv.media_reply(load_req, "PLAYING", 30.0, None).await;
        // Let the drive loop receive MEDIA_STATUS before sending controls.
        tokio::task::yield_now().await;
        tokio::time::sleep(Duration::from_millis(10)).await;
        // Enqueue a burst of seeks followed by a pause: pause must still arrive, and the final seek wins.
        for t in [40.0, 50.0, 60.0, 75.0] {
            assert!(session.send(Command::Seek(t)));
        }
        assert!(session.send(Command::Pause));
        let mut last_seek;
        loop {
            let (_, v) = tv.expect("SEEK").await;
            last_seek = v["currentTime"].as_f64();
            if last_seek == Some(75.0) {
                break;
            }
        }
        assert_eq!(last_seek, Some(75.0));
        tv.expect("PAUSE").await;
    }
}
