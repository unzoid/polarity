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
/// How long a line may take to open, and a word to go out.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long a goodbye may take from the core to the line.
const GOODBYE: Duration = Duration::from_millis(250);
/// How long to wait for another line, the more often it broke the longer.
const WAITS: [u64; 6] = [0, 1, 2, 4, 8, 15];
/// A line that held for this long was a good one.
const GOOD: Duration = Duration::from_secs(20);
/// More than any word of a party.
const MOST_BYTES: usize = 1 << 20;
/// How often the others hear where this player is.
const REPORT: Duration = Duration::from_secs(5);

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

    /// A page of YouTube is not a film, and this app opens none.
    pub fn is_page(&self) -> bool {
        self.url.as_deref().is_some_and(|url| youtube_id(url).is_some())
    }

    fn told(&self) -> PartyMedia {
        if let Some(url) = &self.url {
            return link_media(url);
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
    pub rules: Vec<Rule>,
    pub chat: Vec<Said>,
    pub notes: Vec<Note>,
}

/// The way to the others, while there is a party.
#[derive(Default)]
pub(crate) struct Line {
    out: Option<UnboundedSender<PartyOutbound>>,
    work: Option<JoinHandle<()>>,
    /// Somebody wants to be in a party, and did not leave it.
    is_wanted: bool,
}

/// What a player is doing.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub position: f64,
    pub length: f64,
    pub is_paused: bool,
    pub is_over: bool,
    pub rate: f64,
    pub has_begun: bool,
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

/// The place of a player in the party.
#[derive(Debug)]
pub struct Seat {
    media: Media,
    /// It shows something else than the others see, and nobody waits for it.
    is_alone: bool,
    /// Whether the others were told that it buffers, and since when it does.
    is_stalled: bool,
    waits_since: Option<Instant>,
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
}

fn guest(member: &Member, state: &PartyState, behind: Option<f64>) -> Guest {
    let presence = &member.presence;
    let status = member_status(member, state.playback.as_ref());
    let is_there = !matches!(status, MemberStatus::Disconnected | MemberStatus::Reconnecting | MemberStatus::Away);
    let behind = behind.filter(|gap| is_there && *gap > BEHIND).map(|gap| gap.round() as u32);
    let does = match (behind, status) {
        (Some(behind), _) => Some(say!("{} s behind", behind)),
        (None, MemberStatus::Paused | MemberStatus::Watching) => None,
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
    anyhow::ensure!(
        answer.status() == reqwest::StatusCode::SWITCHING_PROTOCOLS,
        "the server answers {}",
        answer.status()
    );
    let stream = answer.upgrade().await.map_err(reqwest::Error::without_url)?;
    let limits = WebSocketConfig::default().max_message_size(Some(MOST_BYTES)).max_frame_size(Some(MOST_BYTES));
    let mut socket = WebSocketStream::from_raw_socket(stream, Role::Client, Some(limits)).await;
    socket.send(Message::text(plan.join_frame)).await?;
    Ok(socket)
}

type Dialing = BoxFuture<'static, anyhow::Result<WebSocketStream<reqwest::Upgraded>>>;

impl Backend {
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
        let shown = |member: &Member| guest(member, state, shot.behind_seconds.get(member.id()).copied());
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
        Some(Party {
            code: state.code.clone(),
            stands: match state.status {
                _ if state.knocking => Stands::Knocking,
                PartyStatus::Connecting => Stands::Connecting,
                PartyStatus::Live => Stands::Live,
                PartyStatus::Error => Stands::Lost(state.error.clone()),
            },
            is_host: state.host_id.as_ref() == Some(&state.me),
            guests: state.members.iter().map(shown).collect(),
            knockers: state.knockers.iter().map(shown).collect(),
            media: media.map(|media| {
                if let Some(url) = &media.url {
                    return Media::of_link(url);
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
            self.line.lock().unwrap_or_else(PoisonError::into_inner).is_wanted = false;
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
        self.line.lock().unwrap_or_else(PoisonError::into_inner).is_wanted = false;
        self.pass(self.core.party_leave());
        self.desk.wake.notify_one();
    }

    /// Ends it for everybody.
    pub fn end_party(&self) {
        self.line.lock().unwrap_or_else(PoisonError::into_inner).is_wanted = false;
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

    /// Brings this player to the others, or as the host all others to this one.
    pub fn come_together(&self) {
        self.core.party_sync_now();
    }

    /// Takes part with a player that is to show `media`. The others go along if they have to.
    pub fn take_seat(&self, media: Media) -> Option<Seat> {
        let state = self.core.party_state()?;
        let is_same = state.playback.as_ref().is_some_and(|playback| playback.timeline.media.video_id == media.video);
        let is_own = crate::files::path_of(&media.id).is_some();
        let goes = || {
            self.pass_if(self.core.party_act(ActPatch {
                media: Some(media.told()),
                position: Some(0.0),
                paused: Some(false),
                ..ActPatch::default()
            }))
        };
        let is_alone = !is_same && (is_own || !goes());
        self.core.party_follower_attach(&media.video);
        Some(Seat {
            media,
            is_alone,
            is_stalled: false,
            waits_since: None,
            began: Instant::now(),
            reported: None,
            calls: state.resync,
        })
    }

    /// What the player at `seat` has to do. Is asked every [`PACE`]. `None` if there is no party any more.
    pub fn sit(&self, seat: &mut Seat, now: Moment) -> Option<Vec<Do>> {
        let state = self.core.party_state()?;
        let is_there =
            state.playback.as_ref().is_some_and(|playback| playback.timeline.media.video_id == seat.media.video);
        seat.is_alone &= !is_there;
        self.pass(self.core.party_set_away(seat.is_alone));
        if seat.is_alone {
            return Some(Vec::new());
        }
        self.pass(self.core.party_set_waiting(!is_there || !now.has_begun));

        let is_waiting = now.has_begun && now.is_waiting && !now.is_paused;
        seat.waits_since = is_waiting.then(|| seat.waits_since.unwrap_or_else(Instant::now));
        let long = |since: Instant| {
            let shown_after = polar_party::follower::stall_shown_after(
                since.saturating_duration_since(seat.began).as_secs_f64() * 1000.0,
            );
            since.elapsed().as_secs_f64() * 1000.0 >= shown_after
        };
        let is_stalled = seat.waits_since.is_some_and(long);
        let turned = std::mem::replace(&mut seat.is_stalled, is_stalled) != is_stalled;
        self.pass(self.core.party_set_buffering(is_stalled));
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
        self.pass(self.core.party_follower_on_play_pause(now.told()));
    }

    /// The player at `seat` is at another moment, for whatever reason.
    pub fn moved(&self, seat: &mut Seat, now: Moment) {
        seat.began = Instant::now();
        self.core.party_follower_on_seeking(now.told());
    }

    /// The player is gone, but whoever sat there stays in the party.
    pub fn leave_seat(&self, _: Seat) {
        self.core.party_follower_detach();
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
        if media.is_page() {
            return Err(t("Videos of YouTube can't be played here.").into());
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

    /// Goes into the party `enter` leads to, on a line of its own.
    fn hang_on(
        self: &Arc<Self>,
        enter: impl FnOnce(&polar_app::AppCore) -> Result<PartyOutbound, String>,
    ) -> Result<(), String> {
        let before = self.core.party_state().map(|state| state.code);
        let last = enter(&self.core)?;
        if before.is_some() && self.core.party_state().map(|state| state.code) == before {
            return Ok(());
        }
        // What is left to say belongs to the party before.
        self.pass(last);
        let mut line = self.line.lock().unwrap_or_else(PoisonError::into_inner);
        let (out, told) = unbounded_channel();
        let work = self.runtime.spawn(self.clone().attend(told));
        *line = Line { out: Some(out), work: Some(work), is_wanted: true };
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

    fn dialing(self: &Arc<Self>, fails: usize) -> Dialing {
        let own = self.clone();
        let wait = Duration::from_secs(WAITS[fails.min(WAITS.len() - 1)]);
        async move {
            tokio::time::sleep(wait).await;
            let work = async {
                let http = ws_http()?;
                let plan = own.core.party_socket_plan().await?;
                dial(http, plan).await
            };
            tokio::time::timeout(PATIENCE, work).await?
        }
        .boxed()
    }

    /// Holds the line until the party is over.
    async fn attend(self: Arc<Self>, mut told: UnboundedReceiver<PartyOutbound>) {
        let mut beat = tokio::time::interval(BEAT);
        beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut fails = 0;
        let mut socket: Option<(WebSocketStream<reqwest::Upgraded>, Instant)> = None;
        let mut dialing = Some(self.dialing(fails));
        loop {
            let mut is_told = false;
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
                    match answer {
                        Ok(line) => socket = Some((line, Instant::now())),
                        Err(error) => {
                            fails += 1;
                            tracing::warn!("no line to the party: {error:#}");
                            dialing = Some(self.dialing(fails));
                        }
                    }
                    continue;
                }
                heard = async { socket.as_mut().expect("asked below").0.next().await }, if socket.is_some() => match heard {
                    Some(Ok(Message::Text(words))) => {
                        let was_live = self.core.party_state().is_some_and(|state| !state.knocking && state.status == PartyStatus::Live);
                        let out = self.core.party_receive_frame(&words);
                        let is_live = self.core.party_state().is_some_and(|state| !state.knocking && state.status == PartyStatus::Live);
                        if is_live != was_live {
                            self.desk.wake.notify_one();
                        }
                        out
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => {
                        socket = socket.filter(|(_, since)| {
                            fails = if since.elapsed() > GOOD { 0 } else { fails + 1 };
                            false
                        });
                        self.core.party_transport_closed(None)
                    }
                    Some(Ok(_)) => continue,
                },
                _ = beat.tick() => self.core.party_tick(),
            };
            let is_over = out.close || self.core.party_state().is_none();
            if is_over && !is_told {
                // The core forgets the party a moment before its goodbye gets here.
                if let Ok(Some(last)) = tokio::time::timeout(GOODBYE, told.recv()).await {
                    out.frames.extend(last.frames);
                }
            }
            if let Some((line, _)) = &mut socket {
                let speaking = async {
                    for words in out.frames {
                        line.feed(Message::text(words)).await?;
                    }
                    line.flush().await?;
                    if is_over { line.close(None).await } else { Ok(()) }
                };
                if !matches!(tokio::time::timeout(PATIENCE, speaking).await, Ok(Ok(()) | Err(Error::ConnectionClosed)))
                {
                    // Reading finds out as well, and tells the core.
                    tracing::debug!("the party did not hear that");
                }
            }
            if is_over {
                socket = None;
                if self.core.party_state().is_none() {
                    break;
                }
                dialing = None;
            } else if out.reconnect && dialing.is_none() {
                socket = None;
                dialing = Some(self.dialing(fails));
            }
        }
        self.party.notify_one();
        self.desk.wake.notify_one();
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
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::{TcpListener, TcpStream};

    /// Who is there, what they said of themselves, and how to reach them.
    #[derive(Default)]
    struct Hall {
        guests: BTreeMap<String, (UnboundedSender<Value>, Option<Value>)>,
        refs: u64,
    }

    impl Hall {
        fn tell(&self, topic: &str, event: &str, payload: &Value) {
            for (line, _) in self.guests.values() {
                line.send(json!({ "topic": topic, "event": event, "payload": payload, "ref": null })).ok();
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
                    return attend(stream, hall).await;
                }
                let mut asked = vec![0; 8192];
                let count = stream.read(&mut asked).await.unwrap_or_default();
                let asked = String::from_utf8_lossy(&asked[..count]).into_owned();
                let body = if asked.contains("/auth/v1/verify") {
                    json!({ "access_token": "in", "refresh_token": "again", "expires_in": 3600, "user": { "id": "user", "email": "viewer@example.com" } })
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
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let (line, mut told) = unbounded_channel::<Value>();
        let mut own = String::new();
        loop {
            tokio::select! {
                Some(words) = told.recv() => {
                    if words == json!("cut") || socket.send(Message::text(words.to_string())).await.is_err() {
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
                            assert_eq!(payload["access_token"], "in");
                            own = payload["config"]["presence"]["key"].as_str().unwrap().to_owned();
                            hall.guests.insert(own.clone(), (line.clone(), None));
                            line.send(json!({ "topic": topic, "event": "phx_reply", "ref": words["ref"], "join_ref": words["join_ref"], "payload": { "status": "ok", "response": {} } })).ok();
                            let there: serde_json::Map<_, _> = hall.guests.iter().filter_map(|(id, (_, said))| Some((id.clone(), json!({ "metas": [said.clone()?] })))).collect();
                            line.send(json!({ "topic": topic, "event": "presence_state", "payload": there, "ref": null })).ok();
                        }
                        "presence" => {
                            hall.refs += 1;
                            let mut said = payload["payload"].clone();
                            said["phx_ref"] = json!(hall.refs.to_string());
                            let before = hall.guests.get_mut(&own).unwrap().1.replace(said.clone());
                            let leaves = before.map_or(json!({}), |before| json!({ own.clone(): { "metas": [before] } }));
                            hall.tell(topic, "presence_diff", &json!({ "joins": { own.clone(): { "metas": [said] } }, "leaves": leaves }));
                        }
                        "broadcast" => hall.tell(topic, "broadcast", payload),
                        _ => {}
                    }
                }
            }
        }
        let mut hall = hall.lock().unwrap();
        if let Some((_, Some(said))) = hall.guests.remove(&own) {
            let topic = "realtime:party:none";
            hall.tell(topic, "presence_diff", &json!({ "joins": {}, "leaves": { own: { "metas": [said] } } }));
        }
    }

    struct Viewer {
        root: PathBuf,
        backend: Arc<Backend>,
    }

    impl Viewer {
        fn new(name: &str, port: u16) -> Self {
            let root = std::env::temp_dir().join(format!("polarity-party-{name}-{}", std::process::id()));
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
            is_paused: false,
            is_over: false,
            rate: 1.0,
            has_begun: true,
            is_waiting: false,
        }
    }

    /// Does what it is told, and time goes by for it.
    struct Screen<'a> {
        backend: &'a Backend,
        seat: Seat,
        now: Moment,
    }

    impl Screen<'_> {
        /// Goes on for a moment, and returns what it had to do.
        fn go_on(&mut self) -> Vec<Do> {
            let does = self.backend.sit(&mut self.seat, self.now).unwrap();
            for one in &does {
                match *one {
                    Do::Play | Do::Pause => {
                        self.now.is_paused = *one == Do::Pause;
                        self.backend.turned(&mut self.seat, self.now);
                    }
                    Do::Seek(to) => {
                        self.now.position = to;
                        self.backend.moved(&mut self.seat, self.now);
                    }
                    Do::Rate(rate) => self.now.rate = rate,
                }
            }
            std::thread::sleep(PACE);
            if !self.now.is_paused {
                self.now.position += PACE.as_secs_f64() * self.now.rate;
            }
            does
        }
    }

    #[test]
    fn two_people_see_the_same() {
        let tokio = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let door = tokio.block_on(TcpListener::bind(("127.0.0.1", 0))).unwrap();
        let port = door.local_addr().unwrap().port();
        let hall = Arc::new(Mutex::new(Hall::default()));
        tokio.spawn(serve(door, hall.clone()));
        let (one, other) = std::thread::scope(|scope| {
            let other = scope.spawn(|| Viewer::new("other", port));
            (Viewer::new("one", port), other.join().unwrap())
        });

        one.backend.start_party(&film("tt1:1:1"), 100.0, false);
        let mut first = Screen {
            backend: &one.backend,
            seat: one.backend.take_seat(film("tt1:1:1")).unwrap(),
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
            seat: other.backend.take_seat(film("tt1:1:1")).unwrap(),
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
        assert!(other.backend.take_seat(film("tt1:1:2")).unwrap().is_alone);
        assert!(
            one.backend
                .take_seat(Media {
                    id: "file:C:\\Films\\a.mkv".into(),
                    video: "file:C:\\Films\\a.mkv".into(),
                    ..film("")
                })
                .unwrap()
                .is_alone
        );
        one.backend.take_seat(film("tt1:1:2")).unwrap();
        other.until("the next episode is there", |party| {
            party.media.as_ref().is_some_and(|media| media.video == "tt1:1:2")
        });

        // An address goes to the others as it is, and nobody opens a page.
        let ask = |text: String| one.backend.runtime.block_on(one.backend.clone().look_at_link(text));
        let link = Media::of_link("https://media.example.com/open.mkv");
        one.backend.take_seat(link.clone()).unwrap();
        let party =
            other.until("the link is there", |party| party.media.as_ref().is_some_and(|media| media.url.is_some()));
        assert_eq!((party.media.as_ref(), party.giver.is_some()), (Some(&link), true));
        assert_eq!(link.label.as_deref(), Some("media.example.com · open.mkv"));
        assert!(
            ask("https://youtu.be/aaaaaaaaaaa".into()).is_err()
                && ask("file:///C:/a.mkv".into()).is_err()
                && ask("hello".into()).is_err()
        );
        let film = ask(format!("http://127.0.0.1:{port}/open.mkv")).unwrap();
        assert!(film.url.is_some() && ask(format!("http://127.0.0.1:{port}/page")).is_err());

        // A line that breaks is made anew.
        hall.lock().unwrap().guests.values().for_each(|(line, _)| drop(line.send(json!("cut"))));
        std::thread::sleep(Duration::from_millis(400));
        other.until("the line is back", |party| party.stands == Stands::Live);
        one.until("so is the other", |party| party.stands == Stands::Live && party.guests.len() == 2);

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
}
