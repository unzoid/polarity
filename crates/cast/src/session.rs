//! One cast: a TLS connection to the TV, Google's Default Media Receiver launched on it, a link loaded,
//! and the controls and status that go back and forth until it's stopped.
//!
//! The TV's certificate is its own, self-signed: there's no one to check it against, so any is taken.
//! Its handshake signature isn't checked either: against a certificate nobody vouches for that proves
//! nothing, and many TVs send an X.509 v1 certificate the usual parser refuses. What's sent is only the link to play and its
//! title; the TV fetches the link itself.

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
use tokio_rustls::rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio_rustls::TlsConnector;

use crate::frame::{CastMessage, MAX_FRAME};
use crate::messages::{self as m, App, Incoming, Load, MediaState};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How often we ping; the TV drops a sender it hasn't heard from in about 10 s.
const HEARTBEAT: Duration = Duration::from_secs(5);
/// Nothing from the TV for this long: it's gone.
const SILENCE: Duration = Duration::from_secs(20);
/// How often the position is asked for while playing (the TV pushes state changes, and the UI
/// interpolates position between polls).
const POLL: Duration = Duration::from_secs(5);
/// The receiver app has this long to start and take the link.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(25);

/// What the TV is doing.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlayState {
    /// The receiver app is starting or the link is loading.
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
    /// It didn't start, or stopped with an error: why, in words for the viewer.
    Failed(String),
    /// It's over: the video finished ("finished"), or the TV or someone else stopped it ("stopped").
    Ended(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Play,
    Pause,
    Seek(f64),
    /// 0–1.
    Volume(f64),
    Mute(bool),
    /// Stop and close the app on the TV.
    Stop,
}

/// A running cast. Dropping it stops the cast.
pub struct Session {
    commands: mpsc::UnboundedSender<Command>,
}

impl Session {
    /// Connect to the TV at `addr` and play `load` there; what happens comes on `events`.
    pub async fn start(addr: SocketAddr, load: Load, events: mpsc::UnboundedSender<Event>) -> Result<Session, String> {
        Ok(Self::over(connect(addr).await?, load, events))
    }

    /// The same over any connection (a test's in-memory pipe).
    fn over<S: AsyncRead + AsyncWrite + Send + 'static>(
        stream: S,
        load: Load,
        events: mpsc::UnboundedSender<Event>,
    ) -> Session {
        let (commands, rx) = mpsc::unbounded_channel();
        tokio::spawn(run(stream, load, rx, events));
        Session { commands }
    }

    /// False once the cast has ended.
    pub fn send(&self, c: Command) -> bool {
        self.commands.send(c).is_ok()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}

/// Takes the TV's own certificate as it is (see the module docs).
#[derive(Debug)]
struct TvCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for TvCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, tokio_rustls::rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, tokio_rustls::rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, tokio_rustls::rustls::Error> {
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

async fn read_frames<R: AsyncRead + Unpin>(r: R, to: mpsc::UnboundedSender<CastMessage>) {
    let mut r = BufReader::with_capacity(8 * 1024, r);
    let mut len = [0u8; 4];
    let mut body = Vec::with_capacity(1024);
    loop {
        if r.read_exact(&mut len).await.is_err() {
            return;
        }
        let n = u32::from_be_bytes(len) as usize;
        if n > MAX_FRAME {
            return;
        }
        body.resize(n, 0);
        if r.read_exact(&mut body).await.is_err() {
            return;
        }
        match CastMessage::decode(&body) {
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
    async fn send_pair(
        &mut self,
        first: (&str, &str, Value),
        second: (&str, &str, Value),
    ) -> Result<(), String> {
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
}

fn play_state(media: &MediaState) -> PlayState {
    match media.player.as_str() {
        "PLAYING" => PlayState::Playing,
        "PAUSED" => PlayState::Paused,
        "BUFFERING" => PlayState::Buffering,
        _ => PlayState::Idle,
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
    let ended = drive(&mut out, &load, &mut commands, &mut frames, &events).await;
    if let Some(e) = ended {
        let _ = events.send(e);
    }
    reader.abort();
}

/// The cast from start to end; what ended it, if the viewer didn't.
async fn drive<S: AsyncWrite>(
    out: &mut Writer<S>,
    load: &Load,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    frames: &mut mpsc::UnboundedReceiver<CastMessage>,
    events: &mpsc::UnboundedSender<Event>,
) -> Option<Event> {
    let failed = |why: String| Some(Event::Failed(why));
    let r = out.next();
    if let Err(e) =
        out.send_pair((m::RECEIVER_ID, m::NS_CONNECTION, m::connect()), (m::RECEIVER_ID, m::NS_RECEIVER, m::launch(r)))
            .await
    {
        return failed(format!("lost the TV: {e}"));
    }
    let mut status =
        Status { state: PlayState::Loading, position: load.start, duration: None, volume: None, muted: None };
    let _ = events.send(Event::Status(status.clone()));
    let mut app: Option<App> = None;
    let mut media: Option<i64> = None;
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
                    Incoming::Ping => {
                        let _ = out.send(&msg.source, m::NS_HEARTBEAT, m::pong()).await;
                    }
                    Incoming::Receiver { app: running, volume, muted } => {
                        let prev = status.clone();
                        status.volume = volume.or(status.volume);
                        status.muted = muted.or(status.muted);
                        match (&app, running) {
                            // Our app has started: talk to it and hand it the link.
                            (None, Some(a)) => {
                                let r = out.next();
                                if let Err(e) = out
                                    .send_pair(
                                        (&a.transport, m::NS_CONNECTION, m::connect()),
                                        (&a.transport, m::NS_MEDIA, m::load(r, load)),
                                    )
                                    .await
                                {
                                    return failed(format!("lost the TV: {e}"));
                                }
                                app = Some(a);
                            }
                            // Something else took over the TV.
                            (Some(_), None) => return Some(Event::Ended("stopped")),
                            _ => {}
                        }
                        if status != prev {
                            let _ = events.send(Event::Status(status.clone()));
                        }
                    }
                    Incoming::Media(Some(ms)) => {
                        media = Some(ms.session);
                        status.state = play_state(&ms);
                        status.position = ms.position;
                        status.duration = ms.duration.or(status.duration);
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
                    Incoming::Media(None) => {}
                    Incoming::LoadFailed => return failed("The TV couldn't play this file.".into()),
                    Incoming::Refused(why) if media.is_none() => return failed(format!("The TV said no: {why}")),
                    Incoming::Refused(why) => tracing::debug!("cast: refused: {why}"),
                    Incoming::Closed if app.as_ref().is_some_and(|a| a.transport == msg.source) || msg.source == m::RECEIVER_ID => {
                        return Some(Event::Ended("stopped"));
                    }
                    Incoming::Closed | Incoming::Other => {}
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
                if heard.elapsed() > SILENCE {
                    return failed("lost the TV".into());
                }
                if out.send(m::RECEIVER_ID, m::NS_HEARTBEAT, m::ping()).await.is_err() {
                    return failed("lost the TV".into());
                }
            }
            _ = poll.tick(), if status.state == PlayState::Playing => {
                if let Some(a) = &app {
                    let r = out.next();
                    let transport = a.transport.clone();
                    let _ = out.send(&transport, m::NS_MEDIA, m::media_status(r)).await;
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

    /// A TV that does what a Chromecast does with the Default Media Receiver, over an in-memory pipe.
    struct FakeTv {
        r: tokio::io::ReadHalf<DuplexStream>,
        w: WriteHalf<DuplexStream>,
    }

    impl FakeTv {
        async fn next(&mut self) -> CastMessage {
            let mut len = [0u8; 4];
            self.r.read_exact(&mut len).await.unwrap();
            let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
            self.r.read_exact(&mut body).await.unwrap();
            CastMessage::decode(&body).unwrap()
        }
        /// The next message that isn't a heartbeat or a status poll: both come on timers (a poll at once when
        /// playing starts), so a slow machine can see one land before the message a test waits for.
        async fn expect(&mut self, kind: &str) -> (CastMessage, Value) {
            loop {
                let msg = self.next().await;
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
        async fn media(&mut self, state: &str, at: f64, idle: Option<&str>) {
            let mut s =
                json!({ "mediaSessionId": 7, "playerState": state, "currentTime": at, "media": { "duration": 600.0 } });
            if let Some(reason) = idle {
                s["idleReason"] = json!(reason);
            }
            self.say("T", m::NS_MEDIA, json!({ "type": "MEDIA_STATUS", "status": [s] })).await;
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
        let session = Session::over(ours, load, tx);
        let (r, w) = tokio::io::split(theirs);
        (session, FakeTv { r, w }, rx)
    }

    /// The next event, which must be a status.
    async fn status(events: &mut mpsc::UnboundedReceiver<Event>) -> Status {
        match events.recv().await.unwrap() {
            Event::Status(s) => s,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn launches_loads_controls_and_stops() {
        let (session, mut tv, mut events) = cast();
        let (to, _) = tv.expect("CONNECT").await;
        assert_eq!(to.destination, m::RECEIVER_ID);
        let (_, launch) = tv.expect("LAUNCH").await;
        assert_eq!(launch["appId"], m::DEFAULT_RECEIVER);
        assert_eq!(status(&mut events).await.state, PlayState::Loading);
        // The receiver app is up: we connect to it and load the link where the app had it.
        let app = json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": m::DEFAULT_RECEIVER, "sessionId": "S", "transportId": "T" }], "volume": { "level": 0.5, "muted": false } } });
        tv.say(m::RECEIVER_ID, m::NS_RECEIVER, app).await;
        let (to, _) = tv.expect("CONNECT").await;
        assert_eq!(to.destination, "T");
        let (_, load) = tv.expect("LOAD").await;
        assert_eq!(
            (load["media"]["contentId"].as_str(), load["currentTime"].as_f64()),
            (Some("https://media.example.com/film.mp4"), Some(30.0))
        );
        assert_eq!(status(&mut events).await.volume, Some(0.5));
        tv.media("PLAYING", 30.5, None).await;
        let playing = status(&mut events).await;
        assert_eq!((playing.state, playing.position, playing.duration), (PlayState::Playing, 30.5, Some(600.0)));
        // The player's controls reach the media session.
        assert!(session.send(Command::Pause));
        let (_, pause) = tv.expect("PAUSE").await;
        assert_eq!(pause["mediaSessionId"], 7);
        assert!(session.send(Command::Seek(90.0)));
        let (_, seek) = tv.expect("SEEK").await;
        assert_eq!(seek["currentTime"], 90.0);
        // The TV answers a ping.
        tv.say(m::RECEIVER_ID, m::NS_HEARTBEAT, json!({ "type": "PING" })).await;
        tv.expect("PONG").await;
        // Dropping the session closes the app on the TV.
        drop(session);
        let (_, stop) = tv.expect("STOP").await;
        assert_eq!(stop["sessionId"], "S");
    }

    #[tokio::test]
    async fn a_file_the_tv_cant_play_is_said_and_the_end_is_heard() {
        let (_session, mut tv, mut events) = cast();
        tv.expect("CONNECT").await;
        tv.expect("LAUNCH").await;
        let app = json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": m::DEFAULT_RECEIVER, "sessionId": "S", "transportId": "T" }] } });
        tv.say(m::RECEIVER_ID, m::NS_RECEIVER, app).await;
        tv.expect("CONNECT").await;
        tv.expect("LOAD").await;
        tv.say("T", m::NS_MEDIA, json!({ "type": "LOAD_FAILED", "requestId": 2 })).await;
        loop {
            match events.recv().await.unwrap() {
                Event::Failed(why) => break assert!(why.contains("couldn't play"), "{why}"),
                Event::Status(_) => continue,
                other => panic!("{other:?}"),
            }
        }

        let (_s, mut tv, mut events) = cast();
        tv.expect("CONNECT").await;
        tv.expect("LAUNCH").await;
        let app = json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": m::DEFAULT_RECEIVER, "sessionId": "S", "transportId": "T" }] } });
        tv.say(m::RECEIVER_ID, m::NS_RECEIVER, app).await;
        tv.expect("CONNECT").await;
        tv.expect("LOAD").await;
        tv.media("IDLE", 600.0, Some("FINISHED")).await;
        loop {
            match events.recv().await.unwrap() {
                Event::Ended(reason) => break assert_eq!(reason, "finished"),
                Event::Status(_) => continue,
                other => panic!("{other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn burst_volume_and_seek_commands_coalesce_preserving_following_commands() {
        let (session, mut tv, _events) = cast();
        tv.expect("CONNECT").await;
        tv.expect("LAUNCH").await;
        let app = json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": m::DEFAULT_RECEIVER, "sessionId": "S", "transportId": "T" }] } });
        tv.say(m::RECEIVER_ID, m::NS_RECEIVER, app).await;
        tv.expect("CONNECT").await;
        tv.expect("LOAD").await;
        tv.media("PLAYING", 30.0, None).await;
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
