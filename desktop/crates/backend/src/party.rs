//! Watch parties: several people see the same at the same time, each from a source of their own.
//!
//! The rules are those of the core. This holds the line to the others, and says what the window has to show.
//! Nobody hears of a file on this computer, since its name says where it is.

use crate::backend::Backend;
use crate::say;
use crate::title::Kind;
use crate::words::t;
use base64::Engine as _;
use futures::future::{BoxFuture, FutureExt as _};
use futures::{SinkExt as _, StreamExt as _};
use polar_addon::probe::Readiness;
use polar_app::party::{PartyOutbound, PartySocketPlan};
use polar_party::links::{LinkCheck, check_link, is_stream_link, link_media, youtube_id};
use polar_party::{
    ActPatch, EngineSnapshot, FollowerCommand, Member, MemberStatus, PartyMedia, PartyState, PartyStatus, RoomControl,
    RulesPatch, member_status,
};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Error, Message};

/// What can be said without words.
pub const FACES: &[&str] = polar_party::PARTY_REACTIONS;
/// How many letters there are in a code.
pub const LETTERS: usize = polar_party::CODE_LENGTH;
/// How often a player asks whether it is where the others are.
pub const PACE: Duration = Duration::from_millis(polar_party::FOLLOW_MS);
/// Somebody who is this far behind, in seconds, is said to be.
const BEHIND: f64 = polar_party::BEHIND_SHOWN;

const BEAT: Duration = Duration::from_millis(250);
/// How long a line may take to open.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long a WebSocket write may stall before the wedged socket is dropped.
const WRITE_PATIENCE: Duration = Duration::from_secs(3);
/// How long a goodbye may take from the core to the line.
const GOODBYE: Duration = Duration::from_millis(250);
/// How long a final goodbye flush may take on the socket before closing.
const GOODBYE_FLUSH: Duration = Duration::from_millis(500);
/// How long to wait for another line, the more often it broke the longer.
const WAITS: [u64; 6] = [0, 1, 2, 4, 8, 15];
/// A line that held for this long was a good one.
const GOOD: Duration = Duration::from_secs(20);
/// More than any word of a party.
const MOST_BYTES: usize = 1 << 20;
/// How often the others hear where this player is.
const REPORT: Duration = Duration::from_secs(5);
/// Healthy buffer ahead of current position (seconds) before releasing a stall hold.
const RESUME_BUFFER: f64 = 3.0;
/// Near-EOF threshold (seconds from end) where cache is considered full for releasing a stall hold.
const EOF_BUFFER: f64 = 1.0;
/// Safety cap for keeping a local stall latched during a room hold if cache telemetry stalls (aligned with core 12s).
const STALL_HOLD_SAFETY: Duration = Duration::from_secs(12);
/// Fallback grace window before releasing a stall hold when `demuxer-cache-duration` is unreported (`None`).
const STALL_UNKNOWN_CACHE_GRACE: Duration = Duration::from_millis(3500);
/// How often `attend()` checks whether the signed-in JWT refreshed and needs a live `access_token` push.
const TOKEN_REFRESH_POLL: Duration = Duration::from_secs(30);
/// Periodic `access_token` keepalive interval even when the token string has not rotated yet.
const TOKEN_KEEPALIVE: Duration = Duration::from_secs(45 * 60);
/// Maximum queued outbound frame batches per WebSocket writer before treating the socket as wedged.
const WRITE_QUEUE: usize = 64;

/// Something that can be seen together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    pub kind: Kind,
    /// What the title is kept by.
    pub id: String,
    pub video: String,
    pub label: Option<String>,
    /// Where it is, if somebody gave an address instead of a title.
    pub url: Option<String>,
}

impl Media {
    fn of_link(url: &str) -> Self {
        let PartyMedia { meta_id, video_id, label, url, .. } = link_media(url);
        Self { kind: Kind::Movie, id: meta_id, video: video_id, label, url }
    }

    /// The app needs help to play these (`youtube.rs`).
    pub fn is_of_youtube(&self) -> bool {
        self.url.as_deref().is_some_and(|url| youtube_id(url).is_some())
    }

    fn told(&self) -> PartyMedia {
        if let Some(url) = &self.url {
            let link = link_media(url);
            return if self.is_of_youtube() { PartyMedia { label: self.label.clone(), ..link } } else { link };
        }
        // Other apps write S1:E2, this one S1 E2.
        let label = self
            .label
            .as_ref()
            .map(|label| if self.kind == Kind::Series { label.replacen(" E", ":E", 1) } else { label.clone() });
        PartyMedia {
            kind: self.kind.name().to_owned(),
            meta_id: self.id.clone(),
            video_id: self.video.clone(),
            label,
            hint: None,
            url: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Guest {
    pub id: String,
    pub name: String,
    pub avatar: String,
    /// What keeps them from seeing the same as the others, in a word or two.
    pub does: Option<String>,
    /// How many seconds they are behind, once that is worth telling.
    pub behind: Option<u32>,
    pub is_me: bool,
    pub is_host: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub words: String,
    pub is_me: bool,
}

/// Something that is only shown for a moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: String,
    /// The name and the avatar of whom it is about.
    pub who: Option<(String, String)>,
    pub words: String,
    /// It is one of [`FACES`].
    pub is_face: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stands {
    Connecting,
    /// The host has not let anybody in yet.
    Knocking,
    Live,
    /// The line broke, and there will be another one. With words, there will not.
    Lost(Option<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Locked,
    Approve,
    HostOnly,
    Wait,
    Stall,
}

impl Rule {
    pub const ALL: [Self; 5] = [Self::Locked, Self::Approve, Self::HostOnly, Self::Wait, Self::Stall];

    pub fn name(self) -> &'static str {
        match self {
            Self::Locked => t("Nobody Else Can Join"),
            Self::Approve => t("Ask Me Who Joins"),
            Self::HostOnly => t("Only I Control It"),
            Self::Wait => t("Start Together"),
            Self::Stall => t("Wait While Others Load"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Party {
    pub code: String,
    pub stands: Stands,
    pub is_host: bool,
    pub guests: Vec<Guest>,
    /// Who wants to come in.
    pub knockers: Vec<Guest>,
    pub media: Option<Media>,
    /// Who put that on, unless it was the user.
    pub giver: Option<String>,
    pub is_paused: bool,
    /// Who everybody waits for, by name, if the film only stands still for them.
    pub waits_for: Vec<String>,
    /// How many seconds later than for the others the same moment comes in the version that plays here.
    pub offset: f64,
    pub rules: Vec<Rule>,
    pub chat: Vec<Said>,
    pub notes: Vec<Note>,
}

/// The way to the others, while there is a party.
#[derive(Default)]
pub(crate) struct Line {
    /// Monotonic session generation so an old party's closing task cannot touch a new party.
    generation: u64,
    out: Option<UnboundedSender<PartyOutbound>>,
    work: Option<JoinHandle<()>>,
    /// Somebody wants to be in a party, and did not leave it.
    is_wanted: bool,
    /// Permanent auth/config/dial error surfaced when retrying cannot succeed.
    fatal_error: Option<String>,
    #[cfg(test)]
    token_poll: Option<Duration>,
}

/// What a player is doing.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub position: f64,
    pub length: f64,
    /// Until where the film is buffered (`demuxer-cache-time`), in seconds.
    pub loaded: f64,
    /// Exact buffered seconds ahead of current position (`demuxer-cache-duration`), if reported by mpv.
    pub cache_duration: Option<f64>,
    pub is_paused: bool,
    pub is_over: bool,
    pub rate: f64,
    pub has_begun: bool,
    /// True only while actively opening/loading a stream (`Stage::Opening`), false when failed or prompting.
    pub is_loading: bool,
    pub is_waiting: bool,
}

impl Moment {
    fn told(self) -> EngineSnapshot {
        EngineSnapshot {
            current_time: self.position,
            duration: self.length,
            paused: self.is_paused,
            ended: self.is_over,
            playback_rate: self.rate,
            started: self.has_begun,
            buffering: self.is_waiting,
        }
    }
}

/// What a player has to do to be where the others are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Play,
    Pause,
    Seek(f64),
    Rate(f64),
}

/// What a player wants from the party with what it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lead {
    /// To see it with the others, if they do.
    Follows,
    /// To put it on for everybody, from this moment on, in seconds.
    Leads(f64),
    /// To be left alone with it.
    Apart,
}

/// The place of a player in the party.
#[derive(Debug)]
pub struct Seat {
    media: Media,
    /// It shows something else than the others see, and nobody waits for it.
    is_alone: bool,
    /// Cached presence flags last sent to core so steady-state ticks skip redundant lock round-trips.
    sent_away: Option<bool>,
    sent_waiting: Option<bool>,
    sent_buffering: Option<bool>,
    /// Whether the others were told that it buffers, and since when it does.
    is_stalled: bool,
    waits_since: Option<Instant>,
    /// Latched stall while the room is held (`timeline.held && !timeline.paused`), storing when
    /// the hold started so mpv clearing `paused-for-cache` on pause or a `Rule::Stall` hold-rewind
    /// does not prematurely clear buffering before cache refills.
    hold_stalled: Option<Instant>,
    /// When it last began to play somewhere.
    began: Instant,
    reported: Option<Instant>,
    /// How often everybody was asked to come together.
    calls: u64,
}

impl Seat {
    pub fn video(&self) -> &str {
        &self.media.video
    }

    pub fn is_alone(&self) -> bool {
        self.is_alone
    }

    fn update_stall(&mut self, now: Moment, is_room_held: bool, at: Instant) -> bool {
        if !now.has_begun || now.is_over {
            self.waits_since = None;
            self.hold_stalled = None;
            return false;
        }
        if let Some(since) = self.hold_stalled {
            let held_for = at.saturating_duration_since(since);
            let unknown_cache_ready =
                now.cache_duration.is_none() && !now.is_waiting && held_for >= STALL_UNKNOWN_CACHE_GRACE;
            if !is_room_held || held_for >= STALL_HOLD_SAFETY || has_resume_buffer(now) || unknown_cache_ready {
                self.hold_stalled = None;
                self.waits_since = None;
                return false;
            }
            return true;
        }
        if self.is_stalled && is_room_held && !has_resume_buffer(now) {
            self.hold_stalled = Some(at);
            return true;
        }
        let is_waiting = now.is_waiting && !now.is_paused;
        self.waits_since = is_waiting.then(|| self.waits_since.unwrap_or(at));
        let long = |since: Instant| {
            let shown_after = polar_party::follower::stall_shown_after(
                since.saturating_duration_since(self.began).as_secs_f64() * 1000.0,
            );
            at.saturating_duration_since(since).as_secs_f64() * 1000.0 >= shown_after
        };
        let is_stalled = self.waits_since.is_some_and(long);
        if is_stalled && is_room_held {
            self.hold_stalled = Some(at);
        }
        is_stalled
    }
}

fn is_near_eof(now: Moment) -> bool {
    now.length.is_finite()
        && now.length > 0.0
        && (now.position >= now.length - EOF_BUFFER || (now.loaded > 0.0 && now.loaded >= now.length - 0.5))
}

fn has_resume_buffer(now: Moment) -> bool {
    if now.is_waiting {
        return false;
    }
    if is_near_eof(now) {
        return true;
    }
    now.cache_duration.is_some_and(|ahead| ahead.is_finite() && ahead >= RESUME_BUFFER)
}

fn guest(member: &Member, state: &PartyState, behind: Option<f64>, is_other_version: bool) -> Guest {
    let presence = &member.presence;
    let status = member_status(member, state.playback.as_ref());
    let is_there = !matches!(status, MemberStatus::Disconnected | MemberStatus::Reconnecting | MemberStatus::Away);
    let behind = behind.filter(|gap| is_there && *gap > BEHIND).map(|gap| gap.round() as u32);
    let does = match (behind, status) {
        (Some(behind), _) => Some(say!("{} s behind", behind)),
        (None, MemberStatus::Paused | MemberStatus::Watching) => {
            is_other_version.then(|| t("Different version").to_owned())
        }
        (None, status) => Some(t(status.as_str()).to_owned()),
    };
    Guest {
        id: presence.id.clone(),
        name: presence.name.clone(),
        avatar: presence.avatar.clone(),
        does,
        behind,
        is_me: presence.id == state.me,
        is_host: state.host_id.as_ref() == Some(&presence.id),
    }
}

/// Shared HTTP/1.1 client for WebSocket upgrades (friends & watch parties).
/// Two connections never share a pooled HTTP/1.1 socket (`pool_max_idle_per_host(0)`).
pub(crate) fn ws_http() -> anyhow::Result<reqwest::Client> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = crate::http::builder().http1_only().pool_max_idle_per_host(0).build()?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

/// Non-retryable WebSocket handshake/auth/configuration error.
#[derive(Debug)]
struct PermanentDialError(String);

impl std::fmt::Display for PermanentDialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PermanentDialError {}

enum DialError {
    Permanent(String),
    Transient(anyhow::Error),
}

fn is_permanent_plan_message(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    const TRANSIENT: &[&str] = &[
        "500",
        "502",
        "503",
        "504",
        "429",
        "rate limit",
        "rate-limit",
        "too many attempts",
        "timeout",
        "timed out",
        "temporarily unavailable",
        "service unavailable",
        "bad gateway",
        "gateway",
        "overloaded",
        "try again",
        "empty response",
        "something went wrong",
    ];
    if TRANSIENT.iter().any(|needle| lower.contains(needle)) {
        return false;
    }
    const PERMANENT: &[&str] = &[
        "sign in",
        "sign-in",
        "expired",
        "unauthorized",
        "forbidden",
        "not configured",
        "not set up",
        "aren't set up",
        "session changed",
        "not currently in a watch party",
        "no active watch party",
        "invalid supabase url",
        "unsupported url scheme",
        "websocket scheme",
        "invalid url",
        "realtime url",
        "publishable key",
    ];
    PERMANENT.iter().any(|needle| lower.contains(needle))
}

fn classify_plan_error(error: polar_app::AppError) -> DialError {
    match error {
        polar_app::AppError::Network(msg) => DialError::Transient(anyhow::anyhow!(msg)),
        polar_app::AppError::Unsupported(msg) => DialError::Permanent(t(&msg).to_owned()),
        polar_app::AppError::Invalid(msg) => {
            if is_permanent_plan_message(&msg) {
                DialError::Permanent(t(&msg).to_owned())
            } else {
                DialError::Transient(anyhow::anyhow!(msg))
            }
        }
        other => DialError::Transient(anyhow::anyhow!(other.to_string())),
    }
}

fn frame_access_token(frame: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(frame).ok()?;
    parsed.get("payload")?.get("access_token")?.as_str().map(str::to_owned)
}

fn random_unit() -> f64 {
    use std::hash::{BuildHasher as _, Hasher as _};
    let state = std::hash::RandomState::new();
    let mut h = state.build_hasher();
    h.write_u8(0x5a);
    (h.finish() >> 11) as f64 / ((1u64 << 53) as f64)
}

/// Reconnect backoff with ±25% jitter so peers do not reconnect in lockstep.
fn reconnect_delay(fails: usize, jitter_unit: f64) -> Duration {
    let base = WAITS[fails.min(WAITS.len() - 1)];
    if base == 0 {
        return Duration::ZERO;
    }
    let factor = 0.75 + 0.5 * jitter_unit.clamp(0.0, 1.0);
    Duration::from_secs_f64((base as f64) * factor)
}

/// Core (`PartyRoom::reopen`) already applies exponential backoff + jitter before emitting
/// `RoomEffect::Reconnect`. Only apply desktop `reconnect_delay` when `attend()` itself retries
/// an immediate `dial()`/`party_socket_plan()` failure.
fn dial_backoff_for_reconnect(from_dial_fail: bool, fails: usize, jitter_unit: f64) -> Duration {
    if from_dial_fail { reconnect_delay(fails, jitter_unit) } else { Duration::ZERO }
}

/// A line to `plan`, on which the first word is said already.
pub(crate) async fn dial(
    http: reqwest::Client,
    plan: PartySocketPlan,
) -> anyhow::Result<WebSocketStream<reqwest::Upgraded>> {
    let address = plan.ws_url.replacen("ws", "http", 1);
    let random_pair = || {
        use std::hash::{BuildHasher as _, Hasher as _};
        let state = std::hash::RandomState::new();
        let mut h1 = state.build_hasher();
        h1.write_u8(1);
        let mut h2 = state.build_hasher();
        h2.write_u8(2);
        let mut raw = [0u8; 16];
        raw[..8].copy_from_slice(&h1.finish().to_ne_bytes());
        raw[8..].copy_from_slice(&h2.finish().to_ne_bytes());
        raw
    };
    let key = base64::engine::general_purpose::STANDARD.encode(random_pair());
    let asked = http
        .get(address)
        .header("connection", "Upgrade")
        .header("upgrade", "websocket")
        .header("sec-websocket-version", "13")
        .header("sec-websocket-key", key);
    // The address has the key of the server in it, which nobody needs to read in a log.
    let answer = asked.send().await.map_err(reqwest::Error::without_url)?;
    let status = answer.status();
    if status != reqwest::StatusCode::SWITCHING_PROTOCOLS {
        if matches!(status, reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN) {
            return Err(PermanentDialError(t("Your sign-in expired. Sign in again.").to_owned()).into());
        }
        if status.is_client_error()
            && !matches!(status, reqwest::StatusCode::REQUEST_TIMEOUT | reqwest::StatusCode::TOO_MANY_REQUESTS)
        {
            return Err(PermanentDialError(t("The party can't be reached.").to_owned()).into());
        }
        anyhow::bail!("the server answers {status}");
    }
    let stream = answer.upgrade().await.map_err(reqwest::Error::without_url)?;
    let limits = WebSocketConfig::default().max_message_size(Some(MOST_BYTES)).max_frame_size(Some(MOST_BYTES));
    let mut socket = WebSocketStream::from_raw_socket(stream, Role::Client, Some(limits)).await;
    socket.send(Message::text(plan.join_frame)).await?;
    Ok(socket)
}

type Dialing = BoxFuture<'static, Result<(WebSocketStream<reqwest::Upgraded>, Option<String>), DialError>>;
type TokenRefresh = BoxFuture<'static, Result<String, polar_app::AppError>>;

struct OutboundWrite {
    frames: Vec<String>,
    close: bool,
}

struct SocketHandle {
    read: futures::stream::SplitStream<WebSocketStream<reqwest::Upgraded>>,
    write_tx: tokio::sync::mpsc::Sender<OutboundWrite>,
    write_err: tokio::sync::oneshot::Receiver<String>,
    writer: JoinHandle<()>,
    since: Instant,
}

enum SocketEvent {
    WriteFailed(String),
    Heard(Option<Result<Message, Error>>),
}

impl SocketHandle {
    fn new(socket: WebSocketStream<reqwest::Upgraded>, write_patience: Duration) -> Self {
        let (sink, read) = socket.split();
        let (write_tx, rx) = tokio::sync::mpsc::channel(WRITE_QUEUE);
        let (err_tx, write_err) = tokio::sync::oneshot::channel();
        let writer = spawn_writer(sink, rx, err_tx, write_patience);
        Self { read, write_tx, write_err, writer, since: Instant::now() }
    }

    async fn next_event(&mut self) -> SocketEvent {
        tokio::select! {
            biased;
            err = &mut self.write_err => {
                SocketEvent::WriteFailed(err.unwrap_or_else(|_| "write channel closed".to_owned()))
            }
            heard = self.read.next() => SocketEvent::Heard(heard),
        }
    }

    async fn close_with(mut self, frames: Vec<String>) {
        if self.write_tx.try_send(OutboundWrite { frames, close: true }).is_ok() {
            let _ = tokio::time::timeout(GOODBYE_FLUSH, &mut self.writer).await;
        }
        self.writer.abort();
    }
}

impl Drop for SocketHandle {
    fn drop(&mut self) {
        self.writer.abort();
    }
}

fn spawn_writer<S>(
    mut sink: S,
    mut rx: tokio::sync::mpsc::Receiver<OutboundWrite>,
    err_tx: tokio::sync::oneshot::Sender<String>,
    write_patience: Duration,
) -> JoinHandle<()>
where
    S: futures::Sink<Message, Error = Error> + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        while let Some(OutboundWrite { frames, close }) = rx.recv().await {
            let timeout = if close { GOODBYE_FLUSH } else { write_patience };
            let work = async {
                for words in frames {
                    sink.feed(Message::text(words)).await?;
                }
                sink.flush().await?;
                if close {
                    sink.close().await?;
                }
                Ok::<(), Error>(())
            };
            match tokio::time::timeout(timeout, work).await {
                Ok(Ok(())) => {
                    if close {
                        return;
                    }
                }
                Ok(Err(Error::ConnectionClosed | Error::AlreadyClosed)) if close => return,
                Ok(Err(error)) => {
                    let _ = err_tx.send(format!("write failed: {error}"));
                    return;
                }
                Err(_) => {
                    let _ = err_tx.send("write timed out".to_owned());
                    return;
                }
            }
        }
    })
}

impl Backend {
    /// Cheap check for whether a watch party is active without building the full [`Party`] snapshot.
    pub fn has_party(&self) -> bool {
        self.core.party_state().is_some()
    }

    /// Current party code without allocating the full [`Party`] snapshot.
    pub(crate) fn party_code(&self) -> Option<String> {
        self.core.party_state().map(|state| state.code)
    }

    /// Current live party code without allocating the full [`Party`] snapshot.
    pub(crate) fn live_party_code(&self) -> Option<String> {
        self.core
            .party_state()
            .filter(|state| !state.knocking && state.status == PartyStatus::Live)
            .map(|state| state.code)
    }

    /// Waits until something in the party is different.
    pub async fn party_changed(&self) {
        self.party.notified().await;
    }

    pub fn party(&self) -> Option<Party> {
        let shot = self.core.party_snapshot_data()?;
        let state = &shot.state;
        let shown = |member: &Member| {
            let id = member.id();
            guest(member, state, shot.behind_seconds.get(id).copied(), shot.length_gaps.contains_key(id))
        };
        let who = |member: &Option<Member>| {
            member.as_ref().map(|member| (member.presence.name.clone(), member.presence.avatar.clone()))
        };
        let media = state.playback.as_ref().map(|playback| &playback.timeline.media);
        let rules = Rule::ALL.into_iter().filter(|rule| match rule {
            Rule::Locked => state.rules.locked,
            Rule::Approve => state.rules.approve,
            Rule::HostOnly => state.rules.control == RoomControl::Host,
            Rule::Wait => state.rules.wait,
            Rule::Stall => state.rules.stall,
        });
        let notes = state.notes.iter().map(|note| Note {
            id: format!("note {}", note.id),
            who: who(&note.who),
            words: t(&note.text).to_owned(),
            is_face: false,
        });
        let faces = state.reactions.iter().map(|face| Note {
            id: format!("face {}", face.id),
            who: who(&face.who),
            words: face.emoji.clone(),
            is_face: true,
        });
        let fatal = self.line.lock().unwrap_or_else(PoisonError::into_inner).fatal_error.clone();
        Some(Party {
            code: state.code.clone(),
            stands: match state.status {
                PartyStatus::Error => Stands::Lost(state.error.clone().or(fatal)),
                _ if state.knocking => Stands::Knocking,
                PartyStatus::Connecting => Stands::Connecting,
                PartyStatus::Live => Stands::Live,
            },
            is_host: state.host_id.as_ref() == Some(&state.me),
            guests: state.members.iter().map(shown).collect(),
            knockers: state.knockers.iter().map(shown).collect(),
            media: media.map(|media| {
                if let Some(url) = &media.url {
                    // The label of any other link is made here, so that it says where that leads.
                    let link = Media::of_link(url);
                    let label = media.label.clone().filter(|_| link.is_of_youtube()).or(link.label);
                    return Media { label, ..link };
                }
                let kind = Kind::of(&media.kind);
                Media {
                    kind,
                    id: media.meta_id.clone(),
                    video: media.video_id.clone(),
                    label: media.label.as_ref().map(|label| label.replacen(":E", " E", 1)),
                    url: None,
                }
            }),
            giver: state.playback.as_ref().map(|playback| &playback.timeline.by).filter(|by| **by != state.me).map(
                |by| {
                    let member = state.members.iter().find(|member| member.id() == by);
                    member.map_or_else(|| t("Someone").into(), |member| member.presence.name.clone())
                },
            ),
            is_paused: state
                .playback
                .as_ref()
                .is_none_or(|playback| playback.timeline.paused || playback.timeline.held),
            waits_for: shot.waits_for.iter().map(|member| member.presence.name.clone()).collect(),
            offset: shot.offset,
            rules: rules.collect(),
            chat: state
                .chat
                .iter()
                .map(|said| {
                    let (name, avatar) = who(&said.who).unwrap_or_else(|| (t("Someone").into(), String::new()));
                    Said { id: said.id.clone(), name, avatar, words: said.text.clone(), is_me: said.from == state.me }
                })
                .collect(),
            notes: notes.chain(faces).collect(),
        })
    }

    /// Why somebody is not in the party any more, who did not leave it. Is said once.
    pub fn party_over(&self) -> Option<String> {
        if let Some(exit) = self.core.party_exit() {
            self.core.party_dismiss_exit();
            let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
            line.is_wanted = false;
            line.fatal_error = None;
            return Some(t(&exit.text).to_owned());
        }
        let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
        if self.core.party_state().is_some() || !std::mem::take(&mut line.is_wanted) {
            return None;
        }
        // The core tells it nobody but its log.
        let log = self.core.party_log(&[]);
        let words =
            log.rsplit_once("join failed: ").map(|(_, rest)| rest.lines().next().unwrap_or_default().to_owned());
        Some(words.unwrap_or_else(|| t("The party can't be reached.").into()))
    }

    pub fn start_party(self: &Arc<Self>, media: &Media, position: f64, is_paused: bool) {
        self.hang_on(|core| Ok(core.party_start(media.told(), position, is_paused).1)).ok();
    }

    pub fn join_party(self: &Arc<Self>, code: &str) -> Result<(), String> {
        self.hang_on(|core| core.party_join(code).map(|(_, out)| out).map_err(|error| t(&error.to_string()).to_owned()))
    }

    pub fn leave_party(&self) {
        {
            let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
            line.is_wanted = false;
            line.fatal_error = None;
        }
        self.pass(self.core.party_leave());
        self.desk.wake.notify_one();
    }

    /// Ends it for everybody.
    pub fn end_party(&self) {
        {
            let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
            line.is_wanted = false;
            line.fatal_error = None;
        }
        self.pass(self.core.party_end());
        self.desk.wake.notify_one();
    }

    pub fn say_to_party(&self, words: &str) -> bool {
        self.pass_if(self.core.party_send_chat(words))
    }

    pub fn show_face(&self, face: &str) -> bool {
        self.pass_if(self.core.party_send_reaction(face))
    }

    pub fn let_in(&self, id: &str, is_welcome: bool) {
        self.pass(if is_welcome { self.core.party_admit(id) } else { self.core.party_deny(id) });
    }

    pub fn put_out(&self, id: &str) {
        self.pass(self.core.party_kick(id));
    }

    pub fn make_host(&self, id: &str) {
        self.pass(self.core.party_make_host(id));
    }

    pub fn set_rule(&self, rule: Rule, is_on: bool) {
        let mut patch = RulesPatch::default();
        match rule {
            Rule::Locked => patch.locked = Some(is_on),
            Rule::Approve => patch.approve = Some(is_on),
            Rule::HostOnly => patch.control = Some(if is_on { RoomControl::Host } else { RoomControl::Everyone }),
            Rule::Wait => patch.wait = Some(is_on),
            Rule::Stall => patch.stall = Some(is_on),
        }
        self.pass(self.core.party_set_rules(patch));
    }

    /// Where the others are in `video` now, in seconds.
    pub fn party_is_at(&self, video: &str) -> Option<f64> {
        let state = self.core.party_state()?;
        let is_same = state.playback.is_some_and(|playback| playback.timeline.media.video_id == video);
        self.core.party_expected_position().filter(|_| is_same)
    }

    /// Whether the party is currently paused or held on `video`.
    pub fn party_is_paused_on(&self, video: &str) -> bool {
        self.core.party_state().and_then(|state| state.playback).is_some_and(|playback| {
            playback.timeline.media.video_id == video && (playback.timeline.paused || playback.timeline.held)
        })
    }

    /// Whether `video` only stands still because somebody still loads.
    pub fn party_is_held_on(&self, video: &str) -> bool {
        self.core.party_state().and_then(|state| state.playback).is_some_and(|playback| {
            playback.timeline.media.video_id == video && playback.timeline.held && !playback.timeline.paused
        })
    }

    /// Pauses for everybody, also what does not play yet.
    pub fn pause_party(&self) {
        self.pass_if(self.core.party_act(ActPatch { paused: Some(true), ..ActPatch::default() }));
    }

    /// Goes on without whoever still loads.
    pub fn start_anyway(&self) {
        self.pass(self.core.party_start_now());
    }

    /// Whether the user may choose what everybody sees.
    pub fn may_lead(&self) -> bool {
        self.core.party_state().is_some_and(|state| {
            state.rules.control == RoomControl::Everyone || state.host_id.as_ref() == Some(&state.me)
        })
    }

    pub fn is_party_host(&self) -> bool {
        self.core.party_state().is_some_and(|state| !state.knocking && state.host_id.as_ref() == Some(&state.me))
    }

    /// The version of `video` that plays here shows the same moment `by` seconds later than it did. `None` if it
    /// is the one the others have.
    pub fn line_up(&self, video: &str, by: Option<f64>) {
        let now = self.core.party_snapshot_data().map_or(0.0, |shot| shot.offset);
        self.core.party_set_offset(video, by.map_or(0.0, |by| now + by));
    }

    /// The others wait for this window, which opens what they see.
    pub fn come_along(&self) {
        self.pass(self.core.party_set_away(false));
        self.pass(self.core.party_set_waiting(true));
    }

    /// Brings this player to the others, or as the host all others to this one.
    pub fn come_together(&self, position: Option<f64>) {
        let is_host =
            self.core.party_state().is_some_and(|state| !state.knocking && state.host_id.as_ref() == Some(&state.me));
        if is_host
            && let Some(pos) = position.filter(|pos| pos.is_finite())
            && self.pass_if(self.core.party_sync_everyone(Some(pos)))
        {
            return;
        }
        self.core.party_sync_now();
    }

    /// Takes part with a player that is to show `media`. The others go along if it leads.
    pub fn take_seat(&self, media: Media, lead: Lead) -> Option<Seat> {
        let state = self.core.party_state()?;
        let is_same = state.playback.as_ref().is_some_and(|playback| playback.timeline.media.video_id == media.video);
        let is_own = crate::files::path_of(&media.id).is_some();
        let goes = |position: f64| {
            self.pass_if(self.core.party_act(ActPatch {
                media: Some(media.told()),
                position: Some(position),
                paused: Some(false),
                ..ActPatch::default()
            }))
        };
        let is_alone = !is_same && (is_own || !matches!(lead, Lead::Leads(at) if goes(at)));
        self.core.party_follower_attach(&media.video);
        Some(Seat {
            media,
            is_alone,
            sent_away: None,
            sent_waiting: None,
            sent_buffering: None,
            is_stalled: false,
            waits_since: None,
            hold_stalled: None,
            began: Instant::now(),
            reported: None,
            calls: state.resync,
        })
    }

    /// Switches an active seat to `media` without bouncing `away = true` in between.
    pub fn replace_seat(&self, before: Seat, media: Media, lead: Lead) -> Option<Seat> {
        self.core.party_follower_detach();
        drop(before);
        self.take_seat(media, lead)
    }

    /// What the player at `seat` has to do. Is asked every [`PACE`]. `None` if there is no party any more.
    pub fn sit(&self, seat: &mut Seat, now: Moment) -> Option<Vec<Do>> {
        let state = self.core.party_state()?;
        let playback = state.playback.as_ref();
        let is_there = playback.is_some_and(|playback| playback.timeline.media.video_id == seat.media.video);
        seat.is_alone &= !is_there;

        let me_presence = state.members.iter().find(|member| member.id() == state.me).map(|member| &member.presence);
        let cur_away = me_presence.map_or(seat.sent_away.unwrap_or(false), |presence| presence.away);
        let cur_waiting = me_presence.map_or(seat.sent_waiting.unwrap_or(false), |presence| presence.waiting);
        let cur_buffering = me_presence.map_or(seat.sent_buffering.unwrap_or(false), |presence| presence.buffering);

        // If watching something else, or if opening failed / is blocked on a user dialog (e.g. torrent prompt),
        // mark away so Rule::Wait and Rule::Stall do not hold the rest of the room hostage.
        let is_unavailable = !now.has_begun && !now.is_loading;
        let want_away = seat.is_alone || is_unavailable;
        if cur_away != want_away {
            self.pass(self.core.party_set_away(want_away));
            seat.sent_away = Some(want_away);
            if want_away {
                seat.sent_waiting = Some(false);
                seat.sent_buffering = Some(false);
            }
        }
        if want_away {
            seat.waits_since = None;
            seat.hold_stalled = None;
            if std::mem::replace(&mut seat.is_stalled, false) && is_there {
                self.pass(self.core.party_report_position(&seat.media.video, now.position, true, false));
            }
            return Some(Vec::new());
        }

        let want_waiting = !is_there || !now.has_begun;
        if cur_waiting != want_waiting {
            self.pass(self.core.party_set_waiting(want_waiting));
            seat.sent_waiting = Some(want_waiting);
        }

        let is_room_held = is_there && playback.is_some_and(|p| p.timeline.held && !p.timeline.paused);
        let is_stalled = seat.update_stall(now, is_room_held, Instant::now());
        let turned = std::mem::replace(&mut seat.is_stalled, is_stalled) != is_stalled;
        if cur_buffering != is_stalled {
            self.pass(self.core.party_set_buffering(is_stalled));
            seat.sent_buffering = Some(is_stalled);
        }
        if is_there && now.has_begun && (turned || seat.reported.is_none_or(|at| at.elapsed() >= REPORT)) {
            seat.reported = Some(Instant::now());
            self.pass(self.core.party_report_position(
                &seat.media.video,
                now.position,
                now.is_paused || is_stalled,
                is_stalled,
            ));
        }

        let mut commands = Vec::new();
        let mut push_all = |more: Vec<FollowerCommand>| {
            commands.extend(more.into_iter().filter_map(|command| match command {
                FollowerCommand::Play => Some(Do::Play),
                FollowerCommand::Pause => Some(Do::Pause),
                FollowerCommand::Seek(to) => Some(Do::Seek(to.max(0.0))),
                FollowerCommand::SetRate(rate) => Some(Do::Rate(rate)),
                FollowerCommand::Act { .. } => None,
            }));
        };
        if std::mem::replace(&mut seat.calls, state.resync) != state.resync {
            push_all(self.core.party_follower_jump(now.told()));
        }
        let (more, out) = self.core.party_follower_tick(now.told());
        self.pass(out);
        push_all(more);
        if commands.iter().any(|command| matches!(command, Do::Play | Do::Seek(_))) {
            seat.began = Instant::now();
        }
        Some(commands)
    }

    /// The player at `seat` was paused or goes on, by whomever.
    pub fn turned(&self, seat: &mut Seat, now: Moment) {
        seat.began = Instant::now();
        if now.is_paused {
            seat.waits_since = None;
            seat.hold_stalled = None;
        }
        self.pass(self.core.party_follower_on_play_pause(now.told()));
    }

    /// The player at `seat` is at another moment, for whatever reason.
    pub fn moved(&self, seat: &mut Seat, now: Moment) {
        seat.began = Instant::now();
        seat.waits_since = None;
        seat.hold_stalled = None;
        self.core.party_follower_on_seeking(now.told());
    }

    /// Resets follower sync state when the underlying stream retries or swaps sources.
    pub fn restart_seat(&self, seat: &mut Seat) {
        seat.began = Instant::now();
        seat.waits_since = None;
        seat.hold_stalled = None;
        self.core.party_follower_restart();
    }

    /// The player is gone, but whoever sat there stays in the party.
    pub fn leave_seat(&self, seat: Seat) {
        self.core.party_follower_detach();
        let shown = self.core.party_state().and_then(|state| state.playback).map(|now| now.timeline.media.video_id);
        // Whoever goes along to something else opens that in a moment.
        if !seat.is_alone && shown.is_some_and(|shown| shown != seat.media.video) {
            return self.pass(self.core.party_set_waiting(true));
        }
        self.pass(self.core.party_set_away(true));
    }

    fn pass_if(&self, (is_done, out): (bool, PartyOutbound)) -> bool {
        self.pass(out);
        is_done
    }

    fn pass(&self, out: PartyOutbound) {
        if out.frames.is_empty() && !out.reconnect && !out.close {
            return;
        }
        if let Some(line) = &self.line.lock().unwrap_or_else(PoisonError::into_inner).out {
            line.send(out).ok();
        }
    }

    /// Finds out whether there is a film at an address somebody pasted.
    pub async fn look_at_link(self: Arc<Self>, text: String) -> Result<Media, String> {
        let url = match check_link(&text) {
            LinkCheck::Ok(url) => url,
            LinkCheck::Err(words) => return Err(t(&words).into()),
        };
        let media = Media::of_link(&url);
        if let Some(id) = youtube_id(&url) {
            let title = self.look_at_youtube(&id).await?;
            return Ok(Media { label: Some(title).filter(|title| !title.is_empty()).or(media.label), ..media });
        }
        match self.core.stream_ready(&url, &HashMap::new()).await {
            Readiness::NotReady { reason } if !(reason.contains("page") && is_stream_link(&url)) => {
                tracing::info!("no film at a pasted link: {reason}");
                Err(t("There is no video at this link.").into())
            }
            _ => Ok(media),
        }
    }

    /// The others need not wait for somebody who did not open what they see.
    pub fn stay_out(&self) {
        self.pass(self.core.party_set_away(true));
    }

    fn is_current_line(&self, generation: u64) -> bool {
        self.line.lock().unwrap_or_else(PoisonError::into_inner).generation == generation
    }

    /// Runs `f` against `core` only while `generation` is still the active party session.
    /// Holds `self.line` so a room switch in `hang_on` cannot interleave with a stale `attend` task.
    fn run_for_line<R>(&self, generation: u64, f: impl FnOnce(&polar_app::AppCore) -> R) -> Option<R> {
        let line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
        (line.generation == generation).then(|| f(&self.core))
    }

    /// Goes into the party `enter` leads to, on a line of its own.
    fn hang_on(
        self: &Arc<Self>,
        enter: impl FnOnce(&polar_app::AppCore) -> Result<PartyOutbound, String>,
    ) -> Result<(), String> {
        let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
        let before = self.core.party_state().map(|state| state.code);
        let last = enter(&self.core)?;
        if before.is_some() && self.core.party_state().map(|state| state.code) == before {
            return Ok(());
        }
        // What is left to say belongs to the party before.
        if !(last.frames.is_empty() && !last.reconnect && !last.close)
            && let Some(prev) = &line.out
        {
            prev.send(last).ok();
        }
        let generation = line.generation.wrapping_add(1);
        let (out, told) = unbounded_channel();
        #[cfg(test)]
        let token_poll = line.token_poll;
        let work = self.runtime.spawn(self.clone().attend(generation, told));
        *line = Line {
            generation,
            out: Some(out),
            work: Some(work),
            is_wanted: true,
            fatal_error: None,
            #[cfg(test)]
            token_poll,
        };
        drop(line);
        self.desk.wake.notify_one();
        Ok(())
    }

    /// Waits until the last words are said.
    pub(crate) async fn hang_up(&self) {
        let work = {
            let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
            line.out = None;
            line.work.take()
        };
        if let Some(work) = work {
            work.await.ok();
        }
    }

    fn dialing(self: &Arc<Self>, generation: u64, wait: Duration) -> Dialing {
        let own = self.clone();
        async move {
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            if !own.is_current_line(generation) {
                return Err(DialError::Transient(anyhow::anyhow!("superseded party session")));
            }
            let work = async {
                let http = ws_http().map_err(|error| DialError::Permanent(error.to_string()))?;
                let plan = own.core.party_socket_plan().await.map_err(classify_plan_error)?;
                let token = frame_access_token(&plan.join_frame);
                let socket = dial(http, plan).await.map_err(|error| {
                    if let Some(permanent) = error.downcast_ref::<PermanentDialError>() {
                        DialError::Permanent(permanent.0.clone())
                    } else {
                        DialError::Transient(error)
                    }
                })?;
                Ok((socket, token))
            };
            match tokio::time::timeout(PATIENCE, work).await {
                Ok(result) => result,
                Err(_) => Err(DialError::Transient(anyhow::anyhow!("connection timed out"))),
            }
        }
        .boxed()
    }

    fn refreshing_token(self: &Arc<Self>, generation: u64) -> TokenRefresh {
        let own = self.clone();
        async move {
            if !own.is_current_line(generation) {
                return Err(polar_app::AppError::Invalid("No active watch party channel.".into()));
            }
            match tokio::time::timeout(PATIENCE, own.core.party_access_token_frame()).await {
                Ok(result) => result,
                Err(_) => Err(polar_app::AppError::Network("token refresh timed out".into())),
            }
        }
        .boxed()
    }

    /// Holds the line until the party is over.
    async fn attend(self: Arc<Self>, generation: u64, mut told: UnboundedReceiver<PartyOutbound>) {
        let mut beat = tokio::time::interval(BEAT);
        beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        #[cfg(test)]
        let refresh_poll =
            self.line.lock().unwrap_or_else(PoisonError::into_inner).token_poll.unwrap_or(TOKEN_REFRESH_POLL);
        #[cfg(not(test))]
        let refresh_poll = TOKEN_REFRESH_POLL;
        let mut token_tick = tokio::time::interval_at(tokio::time::Instant::now() + refresh_poll, refresh_poll);
        token_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut fails = 0usize;
        let mut socket: Option<SocketHandle> = None;
        let mut dialing = Some(self.dialing(generation, Duration::ZERO));
        let mut refreshing: Option<TokenRefresh> = None;
        let mut last_token: Option<String> = None;
        let mut last_token_sent_at = Instant::now();
        loop {
            let mut is_told = false;
            let mut from_dial_fail = false;
            let mut out = tokio::select! {
                biased;
                out = told.recv() => match out {
                    Some(out) => {
                        is_told = true;
                        out
                    }
                    None => break,
                },
                answer = async { dialing.as_mut().expect("asked below").await }, if dialing.is_some() => {
                    dialing = None;
                    if !self.is_current_line(generation) {
                        break;
                    }
                    match answer {
                        Ok((line, token)) => {
                            socket = Some(SocketHandle::new(line, WRITE_PATIENCE));
                            last_token = token;
                            last_token_sent_at = Instant::now();
                            continue;
                        }
                        Err(DialError::Permanent(reason)) => {
                            tracing::warn!("permanent party dial failure: {reason}");
                            let is_active = {
                                let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
                                if line.generation == generation && self.core.party_state().is_some() {
                                    line.fatal_error = Some(reason.clone());
                                    let _ = self.core.party_transport_closed(Some(&reason));
                                    true
                                } else {
                                    false
                                }
                            };
                            if is_active {
                                self.party.notify_one();
                                self.desk.wake.notify_one();
                            }
                            break;
                        }
                        Err(DialError::Transient(error)) => {
                            fails = fails.saturating_add(1);
                            from_dial_fail = true;
                            let reason = format!("{error:#}");
                            tracing::warn!("no line to the party: {reason}");
                            let Some(out) = self.run_for_line(generation, |core| core.party_transport_closed(Some(&reason))) else {
                                break;
                            };
                            out
                        }
                    }
                }
                refreshed = async { refreshing.as_mut().expect("asked below").await }, if refreshing.is_some() => {
                    refreshing = None;
                    if !self.is_current_line(generation) {
                        break;
                    }
                    match refreshed {
                        Ok(frame) if socket.is_some() => {
                            let token = frame_access_token(&frame);
                            if token != last_token || last_token_sent_at.elapsed() >= TOKEN_KEEPALIVE {
                                last_token = token;
                                last_token_sent_at = Instant::now();
                                PartyOutbound { frames: vec![frame], ..PartyOutbound::default() }
                            } else {
                                continue;
                            }
                        }
                        Ok(_) => continue,
                        Err(error) => {
                            tracing::warn!("party access_token refresh failed: {error}");
                            continue;
                        }
                    }
                }
                event = async { socket.as_mut().expect("asked below").next_event().await }, if socket.is_some() => match event {
                    SocketEvent::WriteFailed(reason) => {
                        tracing::warn!("wedged party socket dropped: {reason}");
                        if let Some(sock) = socket.take()
                            && sock.since.elapsed() > GOOD
                        {
                            fails = 0;
                        }
                        refreshing = None;
                        last_token = None;
                        let Some(out) = self.run_for_line(generation, |core| core.party_transport_closed(Some(&reason))) else {
                            break;
                        };
                        out
                    }
                    SocketEvent::Heard(Some(Ok(Message::Text(words)))) => {
                        let Some((out, live_changed, channel_live)) = self.run_for_line(generation, |core| {
                            let was_live = core.party_state().is_some_and(|state| !state.knocking && state.status == PartyStatus::Live);
                            let out = core.party_receive_frame(&words);
                            let state = core.party_state();
                            let channel_live = state.as_ref().is_some_and(|state| state.status == PartyStatus::Live);
                            let is_live = state.is_some_and(|state| !state.knocking && state.status == PartyStatus::Live);
                            (out, is_live != was_live, channel_live)
                        }) else {
                            break;
                        };
                        if channel_live {
                            fails = 0;
                        }
                        if live_changed {
                            self.desk.wake.notify_one();
                        }
                        out
                    }
                    SocketEvent::Heard(Some(Ok(Message::Ping(_)))) => {
                        if let Some(sock) = &socket {
                            let _ = sock.write_tx.try_send(OutboundWrite { frames: Vec::new(), close: false });
                        }
                        continue;
                    }
                    SocketEvent::Heard(Some(Ok(Message::Close(_)) | Err(_)) | None) => {
                        if let Some(sock) = socket.take()
                            && sock.since.elapsed() > GOOD
                        {
                            fails = 0;
                        }
                        refreshing = None;
                        last_token = None;
                        let Some(out) = self.run_for_line(generation, |core| core.party_transport_closed(None)) else {
                            break;
                        };
                        out
                    }
                    SocketEvent::Heard(Some(Ok(_))) => continue,
                },
                _ = token_tick.tick(), if socket.is_some() && refreshing.is_none() => {
                    let is_live = self
                        .run_for_line(generation, |core| {
                            core.party_state().is_some_and(|state| state.status == PartyStatus::Live)
                        })
                        .unwrap_or(false);
                    if is_live {
                        refreshing = Some(self.refreshing_token(generation));
                    }
                    continue;
                }
                _ = beat.tick() => {
                    let Some(out) = self.run_for_line(generation, |core| core.party_tick()) else {
                        break;
                    };
                    out
                }
            };
            let is_current = self.is_current_line(generation);
            let is_over = out.close || !is_current || self.core.party_state().is_none();
            if is_over && !is_told && is_current {
                // The core forgets the party a moment before its goodbye gets here.
                if let Ok(Some(last)) = tokio::time::timeout(GOODBYE, told.recv()).await {
                    out.frames.extend(last.frames);
                }
            }
            if is_over {
                refreshing = None;
                last_token = None;
                if let Some(sock) = socket.take() {
                    sock.close_with(out.frames).await;
                }
                if !is_current || self.core.party_state().is_none() {
                    break;
                }
                dialing = None;
                continue;
            }
            if !out.frames.is_empty()
                && let Some(sock) = &socket
                && sock.write_tx.try_send(OutboundWrite { frames: out.frames, close: false }).is_err()
            {
                tracing::warn!("party write queue full; dropping wedged socket");
                socket = None;
                refreshing = None;
                last_token = None;
                let Some(closed) =
                    self.run_for_line(generation, |core| core.party_transport_closed(Some("write stalled")))
                else {
                    break;
                };
                if closed.close || self.core.party_state().is_none() {
                    break;
                }
                if closed.reconnect && dialing.is_none() {
                    dialing = Some(self.dialing(generation, Duration::ZERO));
                }
                continue;
            }
            if out.reconnect && dialing.is_none() {
                socket = None;
                refreshing = None;
                last_token = None;
                let wait = dial_backoff_for_reconnect(from_dial_fail, fails, random_unit());
                dialing = Some(self.dialing(generation, wait));
            }
        }
        if let Some(sock) = socket.take() {
            let frames = told.try_recv().map(|last| last.frames).unwrap_or_default();
            sock.close_with(frames).await;
        }
        if self.is_current_line(generation) {
            self.party.notify_one();
            self.desk.wake.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Folders;
    use crate::secrets::Forgetful;
    use polar_app::ArcSecretStore;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::pin::Pin;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::task::{Context, Poll};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::{TcpListener, TcpStream};

    struct GuestConn {
        conn_id: u64,
        tx: UnboundedSender<Value>,
        presence: Option<Value>,
    }

    /// Who is there, what they said of themselves, and how to reach them, scoped per topic.
    #[derive(Default)]
    struct Hall {
        topics: BTreeMap<String, BTreeMap<String, GuestConn>>,
        refs: u64,
        next_conn_id: u64,
        total_joins: u64,
        ws_attempts: u64,
        presence_updates: u64,
        reject_ws_status: Option<u16>,
        reject_ws_remaining: Option<usize>,
        verify_expires_in: Option<u64>,
        refresh_fail_503_remaining: usize,
        refresh_attempts: u64,
        refresh_token_value: Option<String>,
        access_tokens_received: Vec<(u64, String)>,
        delay_ms: u64,
        drop_next_broadcasts: usize,
    }

    impl Hall {
        fn tell(&mut self, topic: &str, event: &str, payload: &Value) {
            if event == "broadcast" && self.drop_next_broadcasts > 0 {
                self.drop_next_broadcasts -= 1;
                return;
            }
            let msg = json!({ "topic": topic, "event": event, "payload": payload, "ref": null });
            let targets: Vec<_> =
                self.topics.get(topic).into_iter().flat_map(|guests| guests.values().map(|g| g.tx.clone())).collect();
            for line in targets {
                line.send(msg.clone()).ok();
            }
        }

        fn cut_all(&self) {
            for guests in self.topics.values() {
                for conn in guests.values() {
                    conn.tx.send(json!("cut")).ok();
                }
            }
        }

        fn cut_topic(&self, topic: &str) {
            if let Some(guests) = self.topics.get(topic) {
                for conn in guests.values() {
                    conn.tx.send(json!("cut")).ok();
                }
            }
        }

        fn cut_member(&self, member_id: &str) {
            for guests in self.topics.values() {
                if let Some(conn) = guests.get(member_id) {
                    conn.tx.send(json!("cut")).ok();
                }
            }
        }
    }

    /// Answers as the server does, as far as a party asks.
    async fn serve(door: TcpListener, hall: Arc<Mutex<Hall>>) {
        while let Ok((mut stream, _)) = door.accept().await {
            let hall = hall.clone();
            tokio::spawn(async move {
                let mut head = [0; 40];
                let count = stream.peek(&mut head).await.unwrap_or_default();
                if head[..count].starts_with(b"GET /realtime") {
                    let reject = {
                        let mut hall = hall.lock().unwrap();
                        hall.ws_attempts += 1;
                        match (hall.reject_ws_status, &mut hall.reject_ws_remaining) {
                            (Some(status), Some(rem)) if *rem > 0 => {
                                *rem -= 1;
                                Some(status)
                            }
                            (Some(_), Some(_)) => None,
                            (Some(status), None) => Some(status),
                            _ => None,
                        }
                    };
                    if let Some(status) = reject {
                        let mut buf = vec![0; 4096];
                        let _ = stream.read(&mut buf).await;
                        let resp =
                            format!("HTTP/1.1 {status} Rejected\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                        let _ = stream.write_all(resp.as_bytes()).await;
                        return;
                    }
                    return attend(stream, hall).await;
                }
                let mut asked = vec![0; 8192];
                let count = stream.read(&mut asked).await.unwrap_or_default();
                let asked = String::from_utf8_lossy(&asked[..count]).into_owned();
                if asked.contains("/auth/v1/token") {
                    let (fail_503, next_token) = {
                        let mut hall = hall.lock().unwrap();
                        hall.refresh_attempts += 1;
                        let fail = if hall.refresh_fail_503_remaining > 0 {
                            hall.refresh_fail_503_remaining -= 1;
                            true
                        } else {
                            false
                        };
                        let tok = hall.refresh_token_value.clone().unwrap_or_else(|| "in-refreshed".to_owned());
                        (fail, tok)
                    };
                    if fail_503 {
                        let body = r#"{"msg":"503 Service Temporarily Unavailable"}"#;
                        let resp = format!(
                            "HTTP/1.1 503 Service Unavailable\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        stream.write_all(resp.as_bytes()).await.ok();
                        return;
                    }
                    let body = json!({
                        "access_token": next_token,
                        "refresh_token": "again-2",
                        "expires_in": 3600,
                        "user": { "id": "user", "email": "viewer@example.com" }
                    })
                    .to_string();
                    let head = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    stream.write_all((head + &body).as_bytes()).await.ok();
                    return;
                }
                let body = if asked.contains("/auth/v1/verify") {
                    let expires_in = hall.lock().unwrap().verify_expires_in.unwrap_or(3600);
                    json!({ "access_token": "in", "refresh_token": "again", "expires_in": expires_in, "user": { "id": "user", "email": "viewer@example.com" } })
                } else {
                    json!([])
                };
                let body = body.to_string();
                if asked.contains("/open.mkv") {
                    let head = b"HTTP/1.1 200 OK\r\ncontent-type: video/x-matroska\r\ncontent-length: 900000000\r\nconnection: close\r\n\r\n\x1a\x45\xdf\xa3";
                    stream.write_all(head).await.ok();
                    return tokio::time::sleep(Duration::from_secs(1)).await;
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all((head + &body).as_bytes()).await.ok();
            });
        }
    }

    async fn attend(stream: TcpStream, hall: Arc<Mutex<Hall>>) {
        let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else { return };
        let (line, mut told) = unbounded_channel::<Value>();
        let conn_id = {
            let mut hall = hall.lock().unwrap();
            hall.next_conn_id += 1;
            hall.next_conn_id
        };
        let mut own = String::new();
        let mut own_topic = String::new();
        loop {
            tokio::select! {
                Some(words) = told.recv() => {
                    if words == json!("cut") {
                        break;
                    }
                    let delay = hall.lock().unwrap_or_else(PoisonError::into_inner).delay_ms;
                    if delay > 0 {
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                    }
                    if socket.send(Message::text(words.to_string())).await.is_err() {
                        break;
                    }
                }
                heard = socket.next() => {
                    let Some(Ok(Message::Text(words))) = heard else { break };
                    let words: Value = serde_json::from_str(&words).unwrap();
                    let (topic, payload) = (words["topic"].as_str().unwrap(), &words["payload"]);
                    let mut hall = hall.lock().unwrap();
                    match words["event"].as_str().unwrap() {
                        "phx_join" => {
                            assert!(
                                payload["access_token"].as_str().is_some_and(|tok| !tok.is_empty()),
                                "expected non-empty access_token on phx_join: {payload}"
                            );
                            own = payload["config"]["presence"]["key"].as_str().unwrap().to_owned();
                            own_topic = topic.to_owned();
                            hall.total_joins += 1;
                            let guests = hall.topics.entry(own_topic.clone()).or_default();
                            guests.insert(own.clone(), GuestConn { conn_id, tx: line.clone(), presence: None });
                            line.send(json!({ "topic": topic, "event": "phx_reply", "ref": words["ref"], "join_ref": words["join_ref"], "payload": { "status": "ok", "response": {} } })).ok();
                            let there: serde_json::Map<_, _> = guests.iter().filter_map(|(id, conn)| Some((id.clone(), json!({ "metas": [conn.presence.clone()?] })))).collect();
                            line.send(json!({ "topic": topic, "event": "presence_state", "payload": there, "ref": null })).ok();
                        }
                        "access_token" => {
                            if let Some(tok) = payload["access_token"].as_str() {
                                hall.access_tokens_received.push((conn_id, tok.to_owned()));
                            }
                        }
                        "presence" => {
                            hall.refs += 1;
                            hall.presence_updates += 1;
                            let mut said = payload["payload"].clone();
                            said["phx_ref"] = json!(hall.refs.to_string());
                            let before = hall
                                .topics
                                .get_mut(&own_topic)
                                .and_then(|guests| guests.get_mut(&own))
                                .filter(|conn| conn.conn_id == conn_id)
                                .and_then(|conn| conn.presence.replace(said.clone()));
                            let leaves = before.map_or(json!({}), |before| json!({ own.clone(): { "metas": [before] } }));
                            hall.tell(topic, "presence_diff", &json!({ "joins": { own.clone(): { "metas": [said] } }, "leaves": leaves }));
                        }
                        "broadcast" => hall.tell(topic, "broadcast", payload),
                        "phx_leave" => break,
                        _ => {}
                    }
                }
            }
        }
        let mut hall = hall.lock().unwrap_or_else(PoisonError::into_inner);
        if !own_topic.is_empty() {
            let removed = hall
                .topics
                .get_mut(&own_topic)
                .filter(|guests| guests.get(&own).is_some_and(|conn| conn.conn_id == conn_id))
                .and_then(|guests| guests.remove(&own));
            if let Some(GuestConn { presence: Some(said), .. }) = removed {
                hall.tell(&own_topic, "presence_diff", &json!({ "joins": {}, "leaves": { own: { "metas": [said] } } }));
            }
        }
    }

    struct Viewer {
        root: PathBuf,
        backend: Arc<Backend>,
    }

    impl Viewer {
        fn new(name: &str, port: u16) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("polarity-party-{name}-{}-{id}", std::process::id()));
            let backend =
                Backend::open(Folders::under(root.clone()), ArcSecretStore::new(Arc::new(Forgetful::default())))
                    .unwrap();
            assert!(backend.settle_at(&format!("http://127.0.0.1:{port}"), "key"));
            let work = backend.spawn(backend.clone().enter_code("viewer@example.com".into(), "123456".into()));
            backend.runtime.block_on(work).unwrap().unwrap();
            Self { root, backend }
        }

        #[track_caller]
        fn until(&self, what: &str, is_so: impl Fn(&Party) -> bool) -> Party {
            for _ in 0..400 {
                if let Some(party) = self.backend.party().filter(&is_so) {
                    return party;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            panic!("{what}: {:?}\n{}", self.backend.party(), self.backend.core.party_log(&[]));
        }

        fn my_id(&self) -> String {
            self.backend.core.party_state().unwrap().me
        }
    }

    impl Drop for Viewer {
        fn drop(&mut self) {
            self.backend.leave_party();
            self.backend.runtime.block_on(self.backend.hang_up());
            std::fs::remove_dir_all(&self.root).ok();
        }
    }

    fn film(video: &str) -> Media {
        Media {
            kind: Kind::Series,
            id: "tt1".into(),
            video: video.into(),
            label: Some("S1 E1 · The Sky".into()),
            url: None,
        }
    }

    fn playing(position: f64) -> Moment {
        Moment {
            position,
            length: 3000.0,
            loaded: position + 30.0,
            cache_duration: Some(30.0),
            is_paused: false,
            is_over: false,
            rate: 1.0,
            has_begun: true,
            is_loading: false,
            is_waiting: false,
        }
    }

    fn start_hall() -> (tokio::runtime::Runtime, u16, Arc<Mutex<Hall>>) {
        let tokio = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let door = tokio.block_on(TcpListener::bind(("127.0.0.1", 0))).unwrap();
        let port = door.local_addr().unwrap().port();
        let hall = Arc::new(Mutex::new(Hall::default()));
        tokio.spawn(serve(door, hall.clone()));
        (tokio, port, hall)
    }

    fn wait_for_joins(hall: &Arc<Mutex<Hall>>, wanted: u64) {
        for _ in 0..400 {
            if hall.lock().unwrap().total_joins >= wanted {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("expected at least {wanted} total_joins, got {}", hall.lock().unwrap().total_joins);
    }

    fn all_connected(party: &Party, count: usize) -> bool {
        party.stands == Stands::Live
            && party.guests.len() == count
            && party.guests.iter().all(|guest| !matches!(guest.does.as_deref(), Some("Reconnecting" | "Disconnected")))
    }

    /// Does what it is told, and time goes by for it.
    struct Screen<'a> {
        backend: &'a Backend,
        seat: Seat,
        now: Moment,
    }

    impl Screen<'_> {
        /// Applies a single `sit()` tick without sleeping.
        fn step(&mut self) -> Vec<Do> {
            let does = self.backend.sit(&mut self.seat, self.now).unwrap();
            for one in &does {
                match *one {
                    Do::Play | Do::Pause => {
                        self.now.is_paused = *one == Do::Pause;
                    }
                    Do::Seek(to) => {
                        self.now.position = to;
                        self.now.loaded = self.now.loaded.max(to + 30.0);
                    }
                    Do::Rate(rate) => self.now.rate = rate,
                }
            }
            does
        }

        /// Goes on for a moment, and returns what it had to do.
        fn go_on(&mut self) -> Vec<Do> {
            let does = self.step();
            std::thread::sleep(PACE);
            if !self.now.is_paused {
                self.now.position += PACE.as_secs_f64() * self.now.rate;
                self.now.loaded = self.now.loaded.max(self.now.position + 30.0);
            }
            does
        }
    }

    #[test]
    fn two_people_see_the_same() {
        let (_tokio, port, hall) = start_hall();
        let (one, other) = std::thread::scope(|scope| {
            let other = scope.spawn(|| Viewer::new("other", port));
            (Viewer::new("one", port), other.join().unwrap())
        });

        one.backend.start_party(&film("tt1:1:1"), 100.0, false);
        let mut first = Screen {
            backend: &one.backend,
            seat: one.backend.take_seat(film("tt1:1:1"), Lead::Leads(0.0)).unwrap(),
            now: playing(100.0),
        };
        let code = one.until("the host is there", |party| party.stands == Stands::Live && party.is_host).code;
        assert_eq!(code.len(), LETTERS);
        assert!(first.go_on().is_empty());

        other.backend.join_party(&code.to_lowercase()).unwrap();
        let party = other.until("the other one is let in", |party| {
            party.stands == Stands::Live && party.media.is_some() && party.guests.len() == 2
        });
        assert_eq!(
            (party.media, party.is_host, party.giver.as_deref()),
            (Some(film("tt1:1:1")), false, Some(&*party.guests.iter().find(|guest| !guest.is_me).unwrap().name))
        );
        one.until("the host sees them", |party| party.guests.len() == 2);

        // Whoever is behind is brought to the others.
        let mut second = Screen {
            backend: &other.backend,
            seat: other.backend.take_seat(film("tt1:1:1"), Lead::Leads(0.0)).unwrap(),
            now: playing(0.0),
        };
        for _ in 0..14 {
            first.go_on();
            second.go_on();
        }
        assert!(
            second.now.position > 100.0 && (first.now.position - second.now.position).abs() < 1.0,
            "{:?} {:?}",
            first.now,
            second.now
        );
        assert!(!first.now.is_paused && !second.now.is_paused);

        // Words and faces come over, and everybody may pause.
        assert!(other.backend.say_to_party("hello there") && other.backend.show_face(FACES[0]));
        let party = one.until("the host hears them", |party| {
            !party.chat.is_empty() && party.notes.iter().any(|note| note.is_face)
        });
        assert_eq!((&*party.chat[0].words, party.chat[0].is_me), ("hello there", false));
        second.now.is_paused = true;
        second.backend.turned(&mut second.seat, second.now);
        one.until("it pauses for both", |party| party.is_paused);
        assert!(first.go_on().contains(&Do::Pause));

        // Only the host leads if they want that. A file of somebody is nobody else's business.
        one.backend.set_rule(Rule::HostOnly, true);
        other.until("the other one knows the rule", |party| party.rules.contains(&Rule::HostOnly));
        assert!(other.backend.take_seat(film("tt1:1:2"), Lead::Leads(0.0)).unwrap().is_alone);
        assert!(
            one.backend
                .take_seat(
                    Media { id: "file:C:\\Films\\a.mkv".into(), video: "file:C:\\Films\\a.mkv".into(), ..film("") },
                    Lead::Leads(0.0)
                )
                .unwrap()
                .is_alone
        );
        one.backend.take_seat(film("tt1:1:2"), Lead::Leads(0.0)).unwrap();
        other.until("the next episode is there", |party| {
            party.media.as_ref().is_some_and(|media| media.video == "tt1:1:2")
        });

        // An address goes to the others as it is.
        let ask = |text: String| one.backend.runtime.block_on(one.backend.clone().look_at_link(text));
        let link = Media::of_link("https://media.example.com/open.mkv");
        one.backend.take_seat(link.clone(), Lead::Leads(0.0)).unwrap();
        let party =
            other.until("the link is there", |party| party.media.as_ref().is_some_and(|media| media.url.is_some()));
        assert_eq!((party.media.as_ref(), party.giver.is_some()), (Some(&link), true));
        assert_eq!(link.label.as_deref(), Some("media.example.com · open.mkv"));
        assert!(ask("file:///C:/a.mkv".into()).is_err() && ask("hello".into()).is_err());
        // A video of YouTube has its title, and no other link can claim to be something else.
        let named = |url: &str| Media { label: Some("A film".into()), ..Media::of_link(url) };
        for (url, label) in [
            ("https://www.youtube.com/watch?v=aaaaaaaaaaa", "A film"),
            ("https://media.example.com/b.mkv", "media.example.com · b.mkv"),
        ] {
            one.backend.take_seat(named(url), Lead::Leads(0.0)).unwrap();
            let party = other.until("the other link is there", |party| {
                party.media.as_ref().is_some_and(|media| media.url.as_deref() == Some(url))
            });
            assert_eq!(party.media.and_then(|media| media.label).as_deref(), Some(label));
        }
        let film = ask(format!("http://127.0.0.1:{port}/open.mkv")).unwrap();
        assert!(film.url.is_some() && ask(format!("http://127.0.0.1:{port}/page")).is_err());

        // A line that breaks is made anew; wait for BOTH peers to actually re-register fresh sockets.
        let joins_before = hall.lock().unwrap().total_joins;
        hall.lock().unwrap().cut_all();
        wait_for_joins(&hall, joins_before + 2);
        other.until("the line is back", |party| all_connected(party, 2));
        one.until("so is the other", |party| all_connected(party, 2));

        one.backend.end_party();
        assert!(one.backend.party().is_none() && one.backend.party_over().is_none());
        for _ in 0..200 {
            if other.backend.party().is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let log = other.backend.core.party_log(&[]);
        assert!(other.backend.party_over().is_some(), "{:?}\n{log}", other.backend.party());
        assert!(other.backend.party_over().is_none(), "it is said once");
    }

    #[test]
    fn the_room_changes_only_for_who_leads_and_waits_for_who_comes_along() {
        let (_tokio, port, _hall) = start_hall();
        let (host, guest) = std::thread::scope(|scope| {
            let guest = scope.spawn(|| Viewer::new("lead-guest", port));
            (Viewer::new("lead-host", port), guest.join().unwrap())
        });
        host.backend.start_party(&film("tt3:1:1"), 0.0, false);
        let code = host.until("host live", |party| party.stands == Stands::Live && party.is_host).code;
        guest.backend.join_party(&code).unwrap();
        guest.until("guest live", |party| all_connected(party, 2) && party.rules.contains(&Rule::Stall));
        let shows = |viewer: &Viewer| viewer.backend.party().unwrap().media.unwrap().video;

        // What somebody has open, or wants for themselves, is not for the others.
        assert!(guest.backend.take_seat(film("tt3:1:9"), Lead::Follows).unwrap().is_alone());
        assert!(guest.backend.take_seat(film("tt3:1:9"), Lead::Apart).unwrap().is_alone());
        assert_eq!(shows(&guest), "tt3:1:1");
        assert!(guest.backend.may_lead());

        let seat = guest.backend.take_seat(film("tt3:1:1"), Lead::Follows).unwrap();
        assert!(!seat.is_alone());
        let mut screen = Screen { backend: &guest.backend, seat, now: playing(0.0) };
        screen.step();
        host.until("the guest is there", |party| party.guests.iter().all(|guest| guest.does.is_none()));

        // The host goes to another film where they left it, and the guest has to close theirs for that.
        let _own = host.backend.take_seat(film("tt4:1:1"), Lead::Leads(600.0)).unwrap();
        guest.until("the other film", |party| party.media.as_ref().is_some_and(|media| media.video == "tt4:1:1"));
        guest.backend.leave_seat(screen.seat);
        let party = host.until("the room waits", |party| !party.waits_for.is_empty());
        let name = party.guests.iter().find(|guest| !guest.is_me).unwrap().name.clone();
        assert_eq!(party.waits_for, [name]);
        // It may have gone on for a moment before the room began to wait.
        let at = host.backend.party_is_at("tt4:1:1").unwrap();
        assert!((600.0..601.0).contains(&at), "{at}");
        assert!(host.backend.party_is_held_on("tt4:1:1"));

        host.backend.start_anyway();
        assert!(!host.backend.party_is_held_on("tt4:1:1"));
        host.backend.line_up("tt4:1:1", Some(10.0));
        assert!(host.backend.party_is_at("tt4:1:1").unwrap() >= 610.0);
        assert_eq!(host.backend.party().unwrap().offset, 10.0);
        host.backend.line_up("tt4:1:1", None);
        assert_eq!(host.backend.party().unwrap().offset, 0.0);

        // Whoever just closes a film is away.
        let own = host.backend.take_seat(film("tt4:1:1"), Lead::Follows).unwrap();
        host.backend.leave_seat(own);
        guest.until("the host is away", |party| party.guests.iter().any(|guest| !guest.is_me && guest.does.is_some()));
    }

    #[test]
    fn six_user_room_sync_chat_reactions_and_jitter() {
        let (_tokio, port, hall) = start_hall();
        hall.lock().unwrap().delay_ms = 15;

        let viewers: Vec<Viewer> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..6).map(|i| scope.spawn(move || Viewer::new(&format!("six-{i}"), port))).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

        let media = film("tt6:1:1");
        viewers[0].backend.start_party(&media, 120.0, false);
        let code = viewers[0].until("host live", |party| party.stands == Stands::Live && party.is_host).code;
        for guest in &viewers[1..] {
            guest.backend.join_party(&code).unwrap();
        }
        for (idx, viewer) in viewers.iter().enumerate() {
            viewer.until(&format!("viewer {idx} sees all 6"), |party| all_connected(party, 6) && party.media.is_some());
        }

        let mut screens: Vec<Screen<'_>> = viewers
            .iter()
            .enumerate()
            .map(|(i, viewer)| Screen {
                backend: &viewer.backend,
                seat: viewer.backend.take_seat(media.clone(), Lead::Leads(0.0)).unwrap(),
                now: playing(if i == 0 { 120.0 } else { (i as f64) * 15.0 }),
            })
            .collect();

        // Inject a dropped broadcast and disconnect two guests mid-playback.
        // Advance each simulated player by real elapsed wall-clock time so host/guests never drift
        // away from the room's monotonic clock under CPU contention or during reconnect waits.
        hall.lock().unwrap().drop_next_broadcasts = 2;
        let mut disconnected = false;
        let mut last_tick = Instant::now();
        let mut converged = false;
        for step in 0..60 {
            let dt = last_tick.elapsed().as_secs_f64();
            last_tick = Instant::now();
            for screen in &mut screens {
                if !screen.now.is_paused {
                    screen.now.position += dt * screen.now.rate;
                    screen.now.loaded = screen.now.loaded.max(screen.now.position + 30.0);
                }
                screen.step();
            }
            if step == 4 && !disconnected {
                disconnected = true;
                let joins_before = hall.lock().unwrap().total_joins;
                let id1 = viewers[2].my_id();
                let id2 = viewers[4].my_id();
                hall.lock().unwrap().cut_member(&id1);
                hall.lock().unwrap().cut_member(&id2);
                wait_for_joins(&hall, joins_before + 2);
                for (idx, viewer) in viewers.iter().enumerate() {
                    viewer.until(&format!("viewer {idx} reconnected"), |party| all_connected(party, 6));
                }
            }
            if disconnected && step >= 8 {
                let host_pos = screens[0].now.position;
                if screens.iter().skip(1).all(|screen| (screen.now.position - host_pos).abs() < 2.0) {
                    converged = true;
                    break;
                }
            }
            std::thread::sleep(PACE);
        }

        let host_pos = screens[0].now.position;
        assert!(
            converged,
            "guests failed to converge after disconnect+jitter: host={host_pos:.2}, guests={:?}",
            screens.iter().skip(1).map(|s| s.now.position).collect::<Vec<_>>()
        );

        // Burst chat and reactions across all 6 members.
        assert!(viewers[1].backend.say_to_party("msg one"));
        assert!(viewers[2].backend.say_to_party("msg two"));
        assert!(viewers[3].backend.say_to_party("msg three"));
        assert!(viewers[4].backend.show_face(FACES[0]));
        viewers[5].until("guest 5 got chat burst and reaction", |party| {
            party.chat.len() >= 3 && party.notes.iter().any(|note| note.is_face)
        });

        // Kick one guest, transfer host to viewer 1, then end party for everyone.
        let kicked_id = viewers[5].my_id();
        viewers[0].backend.put_out(&kicked_id);
        for _ in 0..200 {
            if viewers[5].backend.party().is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(viewers[5].backend.party_over().is_some());

        let next_host_id = viewers[1].my_id();
        viewers[0].backend.make_host(&next_host_id);
        for (idx, viewer) in viewers[..5].iter().enumerate() {
            viewer.until(&format!("viewer {idx} sees viewer 1 as host"), |party| {
                all_connected(party, 5) && party.guests.iter().any(|g| g.id == next_host_id && g.is_host)
            });
        }

        viewers[1].backend.end_party();
        for viewer in [&viewers[0], &viewers[2], &viewers[3], &viewers[4]] {
            for _ in 0..200 {
                if viewer.backend.party().is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            assert!(viewer.backend.party_over().is_some());
        }
    }

    #[test]
    fn stall_rule_holds_without_mpv_pause_play_ping_pong() {
        let (_tokio, port, _hall) = start_hall();
        let (host, guest) = std::thread::scope(|scope| {
            let guest = scope.spawn(|| Viewer::new("stall-guest", port));
            (Viewer::new("stall-host", port), guest.join().unwrap())
        });

        let media = film("tt2:1:1");
        host.backend.start_party(&media, 100.0, false);
        let code = host.until("host live", |party| party.stands == Stands::Live && party.is_host).code;
        // Disable Rule::Wait so an initial guest-join loading hold does not arm the 6s room hold
        // cooldown right before we exercise Rule::Stall on slower CI runners.
        host.backend.set_rule(Rule::Wait, false);
        host.backend.set_rule(Rule::Stall, true);

        guest.backend.join_party(&code).unwrap();
        guest.until("guest live with Stall rule", |party| {
            all_connected(party, 2) && !party.rules.contains(&Rule::Wait) && party.rules.contains(&Rule::Stall)
        });
        host.until("host sees guest", |party| all_connected(party, 2));

        let mut host_screen = Screen {
            backend: &host.backend,
            seat: host.backend.take_seat(media.clone(), Lead::Leads(0.0)).unwrap(),
            now: playing(100.0),
        };
        let mut guest_screen = Screen {
            backend: &guest.backend,
            seat: guest.backend.take_seat(media.clone(), Lead::Leads(0.0)).unwrap(),
            now: playing(100.0),
        };
        // Settle past START_GRACE_MS (2s) and wait for Host to receive Guest's `waiting = false` presence.
        guest_screen.seat.began = Instant::now() - Duration::from_secs(5);
        host_screen.seat.began = Instant::now() - Duration::from_secs(5);
        host_screen.step();
        guest_screen.step();
        host.until("host sees guest watching (waiting = false)", |party| {
            all_connected(party, 2) && party.guests.iter().all(|g| g.does.is_none())
        });

        // Guest starves: mpv fires paused-for-cache = true with empty demuxer cache (`cache_duration = Some(0.0)`).
        guest_screen.now.is_waiting = true;
        guest_screen.now.loaded = guest_screen.now.position;
        guest_screen.now.cache_duration = Some(0.0);
        guest_screen.seat.waits_since = Some(Instant::now() - Duration::from_millis(1200));

        // Drive sit() until host enters `timeline.held == true` and both receive `Do::Pause`.
        let mut guest_paused_by_hold = false;
        let mut host_paused_by_hold = false;
        for _ in 0..160 {
            let h_cmds = host_screen.step();
            if h_cmds.contains(&Do::Pause) {
                host_paused_by_hold = true;
            }
            if !host_screen.now.is_paused {
                host_screen.now.position += 0.05;
                host_screen.now.loaded = host_screen.now.position + 30.0;
            }
            let g_cmds = guest_screen.step();
            if g_cmds.contains(&Do::Pause) {
                guest_paused_by_hold = true;
                // Simulate mpv clearing `paused-for-cache` as soon as `pause = true` is applied!
                guest_screen.now.is_waiting = false;
            }
            if host_paused_by_hold && guest_paused_by_hold {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            host_paused_by_hold && guest_paused_by_hold,
            "host={host_paused_by_hold} guest={guest_paused_by_hold}\nhost:\n{}\nguest:\n{}",
            host.backend.core.party_log(&[]),
            guest.backend.core.party_log(&[])
        );

        // Now mpv is paused (`is_paused = true`, `is_waiting = false`) while cache slowly refills below 3.0s.
        // Room MUST remain held with ZERO premature Do::Play ping-pong!
        for ahead in [0.2, 0.8, 1.5, 2.0, 2.5, 2.8] {
            guest_screen.now.loaded = guest_screen.now.position + ahead;
            guest_screen.now.cache_duration = Some(ahead);
            let g_cmds = guest_screen.step();
            let h_cmds = host_screen.step();
            assert!(!g_cmds.contains(&Do::Play), "premature Do::Play ping-pong at ahead={ahead}s");
            assert!(!h_cmds.contains(&Do::Play), "host unpaused prematurely at ahead={ahead}s");
            assert!(guest_screen.seat.is_stalled, "guest must stay latched stalled at ahead={ahead}s");
            assert!(
                host.backend.core.party_state().unwrap().playback.unwrap().timeline.held,
                "room must stay held at ahead={ahead}s"
            );
            std::thread::sleep(Duration::from_millis(50));
        }

        // Once cache crosses RESUME_BUFFER (>= 3.0s), guest clears stall and both resume cleanly!
        guest_screen.now.loaded = guest_screen.now.position + 3.5;
        guest_screen.now.cache_duration = Some(3.5);
        let mut guest_resumed = false;
        let mut host_resumed = false;
        for _ in 0..80 {
            if guest_screen.step().contains(&Do::Play) {
                guest_resumed = true;
            }
            if host_screen.step().contains(&Do::Play) {
                host_resumed = true;
            }
            if guest_resumed && host_resumed {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(guest_resumed && host_resumed, "both peers must resume once buffer reaches healthy margin");
        assert!(!guest_screen.seat.is_stalled);
        assert!(!host.backend.core.party_state().unwrap().playback.unwrap().timeline.held);
    }

    #[test]
    fn seat_stall_hold_release_edge_cases() {
        assert!(STALL_HOLD_SAFETY <= Duration::from_secs(12), "must align <= 12s with core Wave 2A");
        let base = Instant::now();
        let make_seat = || Seat {
            media: film("tt:1:1"),
            is_alone: false,
            sent_away: None,
            sent_waiting: None,
            sent_buffering: None,
            is_stalled: true,
            waits_since: Some(base),
            hold_stalled: Some(base),
            began: base,
            reported: None,
            calls: 0,
        };
        let stalled_paused = Moment {
            position: 100.0,
            length: 300.0,
            loaded: 101.0,
            cache_duration: Some(1.0),
            is_paused: true,
            is_over: false,
            rate: 1.0,
            has_begun: true,
            is_loading: false,
            is_waiting: false,
        };

        // 1. Stays latched while room held and cache_duration < 3.0s.
        let mut seat = make_seat();
        assert!(seat.update_stall(stalled_paused, true, base + Duration::from_secs(2)));

        // 2. Rule::Stall -7s hold-rewind (remote Do::Seek back 7s while room is held) MUST stay latched!
        let rewound = Moment { position: 93.0, loaded: 0.0, cache_duration: Some(0.5), ..stalled_paused };
        assert!(
            seat.update_stall(rewound, true, base + Duration::from_secs(3)),
            "Rule::Stall -7s hold-rewind must NOT clear latched stall"
        );

        // 3. Sufficient demuxer-cache-duration >= 3.0s releases cleanly even with loaded == 0.0 (non-zero start PTS).
        let healthy = Moment { loaded: 0.0, cache_duration: Some(3.0), ..stalled_paused };
        assert!(!seat.update_stall(healthy, true, base + Duration::from_secs(4)));

        // 4. Releases near EOF (length > 0 && position >= length - 1.0).
        let mut seat_eof = make_seat();
        let near_eof = Moment { position: 299.1, loaded: 299.6, cache_duration: Some(0.5), ..stalled_paused };
        assert!(!seat_eof.update_stall(near_eof, true, base + Duration::from_secs(2)));

        // 5. None demuxer-cache-duration (live / unreported cache) stays latched briefly, then releases cleanly in ~3.5s
        // instead of hanging for 18s!
        let mut seat_unknown = make_seat();
        let unknown_cache = Moment { loaded: 0.0, cache_duration: None, is_waiting: false, ..stalled_paused };
        assert!(seat_unknown.update_stall(unknown_cache, true, base + Duration::from_secs(2)));
        assert!(
            !seat_unknown.update_stall(unknown_cache, true, base + STALL_UNKNOWN_CACHE_GRACE),
            "None cache_duration must release cleanly after short safe grace (~3.5s)"
        );

        // 6. None cache_duration while mpv is still actively waiting stays latched past 4s, bounded by STALL_HOLD_SAFETY.
        let mut seat_waiting_unknown = make_seat();
        let unknown_waiting = Moment { loaded: 0.0, cache_duration: None, is_waiting: true, ..stalled_paused };
        assert!(seat_waiting_unknown.update_stall(unknown_waiting, true, base + Duration::from_secs(5)));
        assert!(!seat_waiting_unknown.update_stall(unknown_waiting, true, base + STALL_HOLD_SAFETY));

        // 7. Releases after STALL_HOLD_SAFETY (12s) even if cache_duration never reaches 3.0s.
        let mut seat_timeout = make_seat();
        assert!(!seat_timeout.update_stall(stalled_paused, true, base + STALL_HOLD_SAFETY));

        // 8. Releases immediately on manual user pause (`is_room_held == false`).
        let mut seat_manual = make_seat();
        assert!(!seat_manual.update_stall(stalled_paused, false, base + Duration::from_secs(1)));

        // 9. Explicit local seek via `Backend::moved` clears hold_stalled (unlike remote Do::Seek).
        let root = std::env::temp_dir().join(format!("polarity-stall-moved-{}", std::process::id()));
        let backend = Backend::open(Folders::under(root.clone()), ArcSecretStore::unavailable()).unwrap();
        let mut seat_local = make_seat();
        backend.moved(&mut seat_local, Moment { position: 150.0, ..stalled_paused });
        assert!(seat_local.hold_stalled.is_none());
        drop(backend);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn host_come_together_syncs_all_guests() {
        let (_tokio, port, _hall) = start_hall();
        let (host, guest) = std::thread::scope(|scope| {
            let guest = scope.spawn(|| Viewer::new("sync-guest", port));
            (Viewer::new("sync-host", port), guest.join().unwrap())
        });

        let media = film("tt3:1:1");
        host.backend.start_party(&media, 100.0, true);
        let code = host.until("host live", |party| party.stands == Stands::Live && party.is_host).code;
        guest.backend.join_party(&code).unwrap();
        guest.until("guest live", |party| all_connected(party, 2) && party.media.is_some());
        host.until("host sees guest", |party| all_connected(party, 2));

        let mut guest_screen = Screen {
            backend: &guest.backend,
            seat: guest.backend.take_seat(media.clone(), Lead::Leads(0.0)).unwrap(),
            now: Moment { is_paused: true, ..playing(100.0) },
        };
        guest_screen.step();

        // Host moves locally to 250.0 and presses Sync (`come_together(Some(250.0))`).
        host.backend.come_together(Some(250.0));
        host.until("synced everyone note", |party| party.notes.iter().any(|note| note.words.contains("synced")));

        let mut guest_jumped = false;
        for _ in 0..80 {
            guest_screen.step();
            if (guest_screen.now.position - 250.0).abs() < 1.0 {
                guest_jumped = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(guest_jumped, "guest did not sync to host position: {:?}", guest_screen.now);

        // Guest calling `come_together(Some(10.0))` must NOT overwrite the room to 10.0; it only resyncs locally.
        guest_screen.now.position = 10.0;
        guest.backend.come_together(Some(10.0));
        let cmds = guest_screen.step();
        assert!(cmds.iter().any(|cmd| matches!(cmd, Do::Seek(to) if (*to - 250.0).abs() < 1.0)), "{cmds:?}");
        assert!((host.backend.party_is_at(&media.video).unwrap() - 250.0).abs() < 1.0);
    }

    #[test]
    fn rapid_seek_burst_converges_to_final_target() {
        let (_tokio, port, _hall) = start_hall();
        let (host, guest) = std::thread::scope(|scope| {
            let guest = scope.spawn(|| Viewer::new("burst-guest", port));
            (Viewer::new("burst-host", port), guest.join().unwrap())
        });

        let media = film("tt4:1:1");
        host.backend.start_party(&media, 100.0, true);
        let code = host.until("host live", |party| party.stands == Stands::Live && party.is_host).code;
        guest.backend.join_party(&code).unwrap();
        guest.until("guest live", |party| all_connected(party, 2) && party.media.is_some());
        host.until("host sees guest", |party| all_connected(party, 2));

        let mut host_screen = Screen {
            backend: &host.backend,
            seat: host.backend.take_seat(media.clone(), Lead::Leads(0.0)).unwrap(),
            now: Moment { is_paused: true, ..playing(100.0) },
        };
        let mut guest_screen = Screen {
            backend: &guest.backend,
            seat: guest.backend.take_seat(media.clone(), Lead::Leads(0.0)).unwrap(),
            now: Moment { is_paused: true, ..playing(100.0) },
        };
        host_screen.step();
        guest_screen.step();

        // Rapid burst of 5 seeks spaced well below SEEK_SETTLE_MS (300ms).
        for target in [150.0, 200.0, 250.0, 300.0, 350.0] {
            host_screen.now.position = target;
            host_screen.now.loaded = target + 30.0;
            host.backend.moved(&mut host_screen.seat, host_screen.now);
            host_screen.step();
            std::thread::sleep(Duration::from_millis(25));
        }

        // Drive BOTH host and guest follower ticks deterministically until both settle on 350.0
        // (no fragile single-shot sleep assumption under CPU contention).
        let mut converged = false;
        for _ in 0..160 {
            host_screen.step();
            guest_screen.step();
            let host_room_at = host.backend.party_is_at(&media.video).unwrap_or_default();
            if (host_room_at - 350.0).abs() < 1.0 && (guest_screen.now.position - 350.0).abs() < 1.0 {
                converged = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(converged, "guest should land on final target 350.0, got {:?}", guest_screen.now);
    }

    #[test]
    fn zombie_socket_write_timeout_and_backoff_recovery() {
        // 1. Reconnect backoff jitter never produces 0ms for fails >= 1 and stays within ±25%.
        assert_eq!(reconnect_delay(0, 0.5), Duration::ZERO);
        for fails in 1..=8 {
            let base = WAITS[fails.min(WAITS.len() - 1)] as f64;
            let lo = reconnect_delay(fails, 0.0).as_secs_f64();
            let hi = reconnect_delay(fails, 1.0).as_secs_f64();
            assert!((lo - base * 0.75).abs() < 1e-6, "fails={fails}: lo={lo}");
            assert!((hi - base * 1.25).abs() < 1e-6, "fails={fails}: hi={hi}");
            assert!(lo > 0.0);
        }

        // 2. Wedged Sink triggers write timeout promptly instead of blocking for 10s.
        struct WedgedSink;
        impl futures::Sink<Message> for WedgedSink {
            type Error = Error;
            fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
                Poll::Ready(Ok(()))
            }
            fn start_send(self: Pin<&mut Self>, _: Message) -> Result<(), Self::Error> {
                Ok(())
            }
            fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
                Poll::Pending
            }
            fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
                Poll::Pending
            }
        }

        let tokio = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        tokio.block_on(async {
            let (tx, rx) = tokio::sync::mpsc::channel(4);
            let (err_tx, err_rx) = tokio::sync::oneshot::channel();
            let started = Instant::now();
            let _writer = spawn_writer(WedgedSink, rx, err_tx, Duration::from_millis(80));
            tx.send(OutboundWrite { frames: vec!["{}".into()], close: false }).await.unwrap();
            let reason = tokio::time::timeout(Duration::from_secs(1), err_rx).await.unwrap().unwrap();
            assert!(reason.contains("timed out"), "unexpected reason: {reason}");
            assert!(started.elapsed() < Duration::from_millis(500));
        });

        // 3. Permanent HTTP 401 on WS dial surfaces Stands::Lost(Some(_)) and stops retrying.
        let (_rt, port, hall) = start_hall();
        hall.lock().unwrap().reject_ws_status = Some(401);
        let viewer = Viewer::new("perm-401", port);
        viewer.backend.start_party(&film("tt5:1:1"), 0.0, false);
        let party = viewer.until("permanent error surfaced", |party| matches!(party.stands, Stands::Lost(Some(_))));
        assert!(matches!(party.stands, Stands::Lost(Some(_))));
        let attempts_after_fail = hall.lock().unwrap().ws_attempts;
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(
            hall.lock().unwrap().ws_attempts,
            attempts_after_fail,
            "permanent dial error must stop spinning instead of re-dialing"
        );
    }

    #[test]
    fn cross_party_switch_isolation() {
        let (_tokio, port, hall) = start_hall();
        let viewer = Viewer::new("switch", port);

        viewer.backend.start_party(&film("tt7:1:1"), 10.0, false);
        let code_a = viewer.until("party A live", |party| party.stands == Stands::Live).code;
        let topic_a = polar_party::party_topic(&code_a);

        // Cut Party A's socket right as we switch to Party B; Party A's closing attend() task must
        // NEVER call party_transport_closed on Party B!
        hall.lock().unwrap().cut_topic(&topic_a);
        viewer.backend.start_party(&film("tt7:1:2"), 20.0, false);
        let party_b = viewer.until("party B live", |party| {
            party.code != code_a
                && party.stands == Stands::Live
                && party.media.as_ref().is_some_and(|m| m.video == "tt7:1:2")
        });
        // Give any lingering Party A task plenty of time to finish; Party B must remain Live!
        std::thread::sleep(Duration::from_millis(400));
        let still_b = viewer.backend.party().expect("party B must remain active");
        assert_eq!(still_b.code, party_b.code);
        assert_eq!(still_b.stands, Stands::Live);
    }

    #[test]
    fn unavailable_stage_does_not_hold_room_and_presence_is_diffed() {
        let (_tokio, port, hall) = start_hall();
        let (host, guest) = std::thread::scope(|scope| {
            let guest = scope.spawn(|| Viewer::new("wait-guest", port));
            (Viewer::new("wait-host", port), guest.join().unwrap())
        });

        let media = film("tt8:1:1");
        host.backend.start_party(&media, 50.0, false);
        let code = host.until("host live", |party| party.stands == Stands::Live && party.is_host).code;
        host.backend.set_rule(Rule::Wait, true);

        guest.backend.join_party(&code).unwrap();
        guest.until("guest live", |party| all_connected(party, 2) && party.rules.contains(&Rule::Wait));
        host.until("host sees guest", |party| all_connected(party, 2));

        let mut guest_seat = guest.backend.take_seat(media.clone(), Lead::Leads(0.0)).unwrap();
        // Stage::Opening (`is_loading = true, has_begun = false`) reports waiting = true.
        let opening = Moment { has_begun: false, is_loading: true, ..playing(50.0) };
        guest.backend.sit(&mut guest_seat, opening);
        guest.until("guest waiting while opening", |party| {
            party.guests.iter().any(|g| g.is_me && g.does.as_deref() == Some("Loading"))
        });

        // Stage::Failed / Stage::Asking (`is_loading = false, has_begun = false`) marks away, releasing Rule::Wait!
        let failed = Moment { has_begun: false, is_loading: false, ..playing(50.0) };
        guest.backend.sit(&mut guest_seat, failed);
        guest.until("guest away on failure/prompt", |party| {
            party.guests.iter().any(|g| g.is_me && g.does.as_deref() == Some("Away"))
        });
        host.until("host does not stay held on failed guest", |party| {
            !party.is_paused && party.guests.iter().any(|g| !g.is_me && g.does.as_deref() == Some("Away"))
        });

        // Steady-state `Playing` ticks must not spam presence updates.
        let mut host_seat = host.backend.take_seat(media, Lead::Leads(0.0)).unwrap();
        let steady = playing(50.0);
        host.backend.sit(&mut host_seat, steady);
        guest.backend.sit(&mut guest_seat, steady);
        // Wait for BOTH peers (including remote presence_diff after SETTLE_MS) to observe Watching.
        host.until("host sees guest back to watching", |party| party.guests.iter().all(|g| g.does.is_none()));
        guest.until("guest back to watching", |party| party.guests.iter().all(|g| g.does.is_none()));
        let seq_of = |viewer: &Viewer| {
            let st = viewer.backend.core.party_state().unwrap();
            st.members.iter().find(|m| m.id() == st.me).unwrap().presence.seq
        };
        let (host_seq_before, guest_seq_before) = (seq_of(&host), seq_of(&guest));
        let before_updates = hall.lock().unwrap().presence_updates;
        for _ in 0..10 {
            host.backend.sit(&mut host_seat, steady);
            guest.backend.sit(&mut guest_seat, steady);
        }
        assert_eq!(seq_of(&host), host_seq_before, "steady-state sit() must not bump host presence seq");
        assert_eq!(seq_of(&guest), guest_seq_before, "steady-state sit() must not bump guest presence seq");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            hall.lock().unwrap().presence_updates,
            before_updates,
            "steady-state sit() must not emit redundant presence updates"
        );
    }

    #[test]
    fn jwt_access_token_refresh_transient_503_and_no_double_backoff() {
        // 1. Unit assertions: plan error classification treats transient HTTP 5xx/429/rate-limit/timeout
        // as Transient, and genuine auth/config/expired-session errors as Permanent.
        for transient_msg in [
            "500 Internal Server Error",
            "502 Bad Gateway",
            "503 Service Temporarily Unavailable",
            "504 Gateway Timeout",
            "429 Too Many Requests",
            "Too many attempts. Try again in a few minutes.",
            "rate-limit exceeded",
            "request timeout",
            "Something went wrong.",
            "Server returned an empty response.",
        ] {
            assert!(
                matches!(
                    classify_plan_error(polar_app::AppError::Invalid(transient_msg.into())),
                    DialError::Transient(_)
                ),
                "expected Transient for {transient_msg:?}"
            );
        }
        assert!(matches!(
            classify_plan_error(polar_app::AppError::Network("connection reset".into())),
            DialError::Transient(_)
        ));
        for permanent_msg in [
            "Your sign-in expired. Sign in again.",
            "Sign in to sync your account.",
            "Account session changed before token refresh completed.",
            "Not currently in a watch party.",
            "Invalid Supabase URL: bad host",
        ] {
            assert!(
                matches!(
                    classify_plan_error(polar_app::AppError::Invalid(permanent_msg.into())),
                    DialError::Permanent(_)
                ),
                "expected Permanent for {permanent_msg:?}"
            );
        }
        assert!(matches!(
            classify_plan_error(polar_app::AppError::Unsupported(
                "Account server is not configured in this build.".into()
            )),
            DialError::Permanent(_)
        ));

        // 2. Unit assertion: core-initiated `out.reconnect` NEVER layers a second desktop `reconnect_delay`.
        assert_eq!(dial_backoff_for_reconnect(false, 5, 1.0), Duration::ZERO);
        assert_eq!(dial_backoff_for_reconnect(false, 1, 0.5), Duration::ZERO);
        assert!(dial_backoff_for_reconnect(true, 1, 0.5) >= Duration::from_millis(750));

        // 3. Integration: 1h JWT `access_token` refresh pushes Phoenix `access_token` frame on the live socket
        // without reconnecting!
        let (_rt1, port1, hall1) = start_hall();
        {
            let mut h = hall1.lock().unwrap();
            // 63s expiry -> valid during sign-in & phx_join, then crosses the 60s needs_refresh boundary ~3s later!
            h.verify_expires_in = Some(63);
            h.refresh_token_value = Some("in-refreshed-2h".into());
        }
        let viewer1 = Viewer::new("jwt-refresh", port1);
        viewer1.backend.line.lock().unwrap().token_poll = Some(Duration::from_millis(100));
        viewer1.backend.start_party(&film("tt9:1:1"), 0.0, false);
        viewer1.until("viewer1 live", |party| party.stands == Stands::Live);
        let mut saw_refresh = false;
        for _ in 0..160 {
            let received = hall1.lock().unwrap().access_tokens_received.clone();
            if received.iter().any(|(_, tok)| tok == "in-refreshed-2h") {
                saw_refresh = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            saw_refresh,
            "attend() must emit Phoenix access_token frame upon JWT refresh (refresh_attempts={}, received={:?})",
            hall1.lock().unwrap().refresh_attempts,
            hall1.lock().unwrap().access_tokens_received
        );
        assert_eq!(
            hall1.lock().unwrap().total_joins,
            1,
            "access_token refresh must reuse the live socket without reconnecting"
        );

        // 4. Integration: transient HTTP 503 on `/auth/v1/token` retries instead of permanent exit,
        // AND transient HTTP 503 on WS upgrade recovers promptly without double backoff!
        let (_rt2, port2, hall2) = start_hall();
        {
            let mut h = hall2.lock().unwrap();
            // 62s expiry -> sign-in succeeds cleanly, then crosses the 60s needs_refresh boundary ~2s later.
            h.verify_expires_in = Some(62);
            h.refresh_token_value = Some("in-after-503".into());
        }
        let viewer2 = Viewer::new("transient-503", port2);
        std::thread::sleep(Duration::from_millis(2200));
        {
            let mut h = hall2.lock().unwrap();
            h.refresh_fail_503_remaining = 2;
            // Also fail the first WS upgrade with HTTP 503 to verify no double backoff.
            h.reject_ws_status = Some(503);
            h.reject_ws_remaining = Some(1);
        }
        let started = Instant::now();
        viewer2.backend.start_party(&film("tt9:1:2"), 0.0, false);
        viewer2
            .until("viewer2 recovers past transient 503 token refresh + ws 503", |party| party.stands == Stands::Live);
        assert!(
            hall2.lock().unwrap().refresh_attempts >= 3,
            "expected >= 3 refresh attempts (2x 503 + 1x 200), got {}",
            hall2.lock().unwrap().refresh_attempts
        );
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "transient recovery must not double-backoff (elapsed {:?})",
            started.elapsed()
        );
    }

    #[test]
    fn mid_drag_held_time_does_not_pollute_follower_or_inflate_seek_lag_and_restart_seat_resets_follower() {
        let mut follower = polar_party::PartyFollower::new("tt-drag");
        let pb = polar_party::Playback {
            timeline: polar_party::Timeline {
                v: 1,
                by: "host".into(),
                media: polar_party::PartyMedia {
                    kind: "movie".into(),
                    meta_id: "tt-drag".into(),
                    video_id: "tt-drag".into(),
                    label: None,
                    hint: None,
                    url: None,
                },
                paused: false,
                held: false,
                position: 100.0,
                lag: 0.0,
            },
            at_ms: 0.0,
        };
        let base_snap = EngineSnapshot {
            current_time: 100.0,
            duration: 1000.0,
            paused: false,
            ended: false,
            playback_rate: 1.0,
            started: true,
            buffering: false,
        };
        // Initial sync at t = 0ms.
        assert!(follower.tick(Some(&pb), &base_snap, 0.0).is_empty());

        // Simulate `Held::Time` drag lasting 1.5s (> 1s, 6 ticks of 250ms) scrubbing to 500s:
        // Player::sit skips `backend.sit` while dragging, so PartyFollower receives ZERO scrub ticks.
        let is_dragging_time = true;
        for step in 1..=6 {
            let preview_pos = 100.0 + (step as f64) * 65.0;
            if !is_dragging_time {
                let _ = follower.tick(
                    Some(&pb),
                    &EngineSnapshot { current_time: preview_pos, ..base_snap },
                    (step as f64) * 250.0,
                );
            }
        }

        // Verify seek_lag was NOT inflated from default 0.4s:
        // At t=1500ms, expected room position is 101.5s; a jump seek must target ~101.9s (101.5 + 0.4), NOT 102.75s!
        let mut lag_probe = follower.clone();
        let jump_cmds = lag_probe.tick(Some(&pb), &EngineSnapshot { current_time: 50.0, ..base_snap }, 1500.0);
        assert!(
            matches!(jump_cmds.as_slice(), [FollowerCommand::Seek(t)] if (*t - 101.9).abs() < 0.05),
            "seek_lag must remain baseline 0.4s (expected ~101.9s), got {jump_cmds:?}"
        );

        // On drag release at 350.0 (t = 1500ms): single final drop broadcasts 350.0 cleanly after SEEK_SETTLE_MS.
        let drop_snap = EngineSnapshot { current_time: 350.0, buffering: false, ..base_snap };
        follower.on_seeking(Some(&pb), &drop_snap, 1500.0);
        assert!(follower.tick(Some(&pb), &drop_snap, 1650.0).is_empty());
        assert_eq!(
            follower.tick(Some(&pb), &drop_snap, 1850.0),
            vec![FollowerCommand::Act { paused: None, position: Some(350.0) }]
        );

        // Verify `Backend::restart_seat` invokes `party_follower_restart` and clears stall latch cleanly.
        let root = std::env::temp_dir().join(format!("polarity-restart-seat-{}", std::process::id()));
        let backend = Backend::open(Folders::under(root.clone()), ArcSecretStore::unavailable()).unwrap();
        let media = film("tt-restart");
        let _ = backend.core.party_start(media.told(), 100.0, false);
        let mut seat = backend.take_seat(media, Lead::Leads(0.0)).unwrap();
        seat.hold_stalled = Some(Instant::now());
        // Sync follower first via tick, then restart_seat resets follower to unsynced & clears hold_stalled.
        let _ = backend.sit(&mut seat, playing(100.0));
        backend.restart_seat(&mut seat);
        assert!(seat.hold_stalled.is_none());
        let out = backend.core.party_follower_on_play_pause(EngineSnapshot { paused: true, ..playing(100.0).told() });
        assert!(out.frames.is_empty(), "restarted follower must re-sync before broadcasting play/pause");
        drop(backend);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn forward_then_back_hop_while_seeking_broadcasts_final_target_never_intermediate() {
        let mut follower = polar_party::PartyFollower::new("tt-hop");
        let pb = polar_party::Playback {
            timeline: polar_party::Timeline {
                v: 1,
                by: "host".into(),
                media: polar_party::PartyMedia {
                    kind: "movie".into(),
                    meta_id: "tt-hop".into(),
                    video_id: "tt-hop".into(),
                    label: None,
                    hint: None,
                    url: None,
                },
                paused: true,
                held: false,
                position: 100.0,
                lag: 0.0,
            },
            at_ms: 0.0,
        };
        let paused_snap = EngineSnapshot {
            current_time: 100.0,
            duration: 1000.0,
            paused: true,
            ended: false,
            playback_rate: 1.0,
            started: true,
            buffering: false,
        };
        assert!(follower.tick(Some(&pb), &paused_snap, 0.0).is_empty());

        // hop(+10s) -> 110.0 while seeking (buffering = true).
        follower.on_seeking(Some(&pb), &EngineSnapshot { current_time: 110.0, buffering: true, ..paused_snap }, 100.0);
        // hop(-10s) -> 100.0 coalesced while Seek #1 is still in flight; Seek #1's delayed playback-restart
        // is ignored by SeekTracker so buffering stays true and current_time stays at final target 100.0!
        follower.on_seeking(Some(&pb), &EngineSnapshot { current_time: 100.0, buffering: true, ..paused_snap }, 140.0);
        assert!(
            follower
                .tick(Some(&pb), &EngineSnapshot { current_time: 100.0, buffering: true, ..paused_snap }, 500.0)
                .is_empty(),
            "must not broadcast intermediate +10s position while Seek #2 is still in flight"
        );
        // Seek #2 completes on 100.0 -> broadcasts 100.0, NEVER 110.0!
        assert_eq!(
            follower.tick(Some(&pb), &EngineSnapshot { current_time: 100.0, buffering: false, ..paused_snap }, 550.0),
            vec![FollowerCommand::Act { paused: None, position: Some(100.0) }]
        );
    }
}
