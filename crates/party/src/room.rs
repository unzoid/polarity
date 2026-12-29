//! Deterministic watch-party room state machine (`src/lib/party/room.ts`).
//!
//! Emits explicit [`RoomEffect`]s (broadcast messages, presence tracks, reconnects, lifecycle events)
//! driven by [`PartyRoom::tick`], incoming Realtime frames, and local UI/player actions.

use std::collections::{HashMap, HashSet, VecDeque};

use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::messages::{
    clean_text, parse_message, round_trip, takes_over, PartyMedia, PartyMessage, PartyPresence, Refusal, RoomControl,
    RoomRules, Timeline, TimelineRef, OUT_MAX, PARTY_REACTIONS, POSITION_MAX, V_JUMP_MAX,
};

/// How long a guest stays held without hearing from the host that the hold goes on.
pub const HOLD_LEASE_MS: f64 = 12_000.0;
/// How often the host says that. Two of them may get lost.
const HOLD_HEARTBEAT_MS: f64 = 3_500.0;
/// How long everybody waits for the start of something at most. The host can end it before.
pub const LOADING_HOLD_MAX_MS: f64 = 60_000.0;
const LOADING_BUDGET_MS: f64 = 90_000.0;
/// How long a new video stays at its beginning until the others said whether they have to load it.
const START_GATE_MS: f64 = 4_000.0;
const LOADING_COOLDOWN_MS: f64 = 6_000.0;
pub const STALL_SETTLE_MS: f64 = 500.0;
pub const STALL_HOLD_MAX_MS: f64 = 20_000.0;
pub const STALL_HOLDS_MAX: usize = 3;
pub const STALL_WINDOW_MS: f64 = 120_000.0;
pub const STALL_REWIND_MAX: f64 = 0.35;
const STALL_FRESH_MS: f64 = 5_000.0;
const ROOM_HOLD_MS: f64 = 10_000.0;
const STALL_BUDGET_MS: f64 = 30_000.0;
const ROOM_COOLDOWN_MS: f64 = 20_000.0;
/// How long nobody waits for whoever loads after the host went on without them.
const GO_ON_MS: f64 = 60_000.0;
/// Two who both take themselves for the host don't answer each other's holds faster than this.
const HOLD_FLIP_MS: f64 = 1_000.0;
/// How long somebody who was turned away is turned away again without asking the host.
const DENIED_MS: f64 = 120_000.0;
/// A host who lost the line gets the room back after being there for so long.
const RETURN_MS: f64 = 5_000.0;
/// Versions whose lengths differ by more than this, in seconds, are not the same.
pub const SAME_LENGTH: f64 = 5.0;
pub(crate) const MAX_PEERS: usize = 128;
pub const HEARTBEAT_MS: f64 = 10_000.0;
pub const PAUSED_HEARTBEAT_MS: f64 = 30_000.0;
pub const RULES_HEARTBEAT_MS: f64 = 60_000.0;
pub const PING_MS: f64 = 5_000.0;
pub const STEADY_PING_MS: f64 = 8_000.0;
pub const LIVE_MS: f64 = 3.0 * STEADY_PING_MS + 2_000.0;
pub const GHOST_MS: f64 = LIVE_MS + 4_000.0;
pub const ECHO_MISSES: u32 = 3;
pub const JOIN_GIVE_UP_MS: f64 = 30_000.0;
pub const DUTY_MS: f64 = 2_000.0;
pub const JOIN_TIMEOUT_MS: f64 = 8_000.0;
pub const NOTE_MS: f64 = 3_500.0;
pub const REACTION_MS: f64 = 2_800.0;
pub const REACTION_COOLDOWN_MS: f64 = 250.0;
pub const REACTION_MAX: usize = 16;
pub const CHAT_MAX: usize = 60;
pub const ANSWER_MS: f64 = 1_000.0;
pub const HEAL_MS: f64 = 3_000.0;
pub const PRESENCE_MAX: usize = 5;
pub const PRESENCE_WINDOW_MS: f64 = 32_000.0;
pub const SETTLE_MS: f64 = 1_000.0;
pub const GONE_MS: f64 = 6_000.0;
pub const BEHIND_SHOWN: f64 = 2.0;

pub const CODE_LENGTH: usize = 6;
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

const UNREACHABLE: &str = "Couldn't reach the watch party. Check your connection.";
const NOT_SET_UP: &str =
    "Watch parties aren't set up on this server yet. Apply the watch_parties migration in Supabase.";
pub const KICKED: &str = "The host removed you from the watch party.";
pub const ENDED: &str = "The host ended the watch party.";

pub fn normalize_code(input: &str) -> String {
    input.chars().map(|c| c.to_ascii_uppercase()).filter(|c| c.is_ascii_alphanumeric()).take(CODE_LENGTH).collect()
}

pub fn generate_code() -> String {
    let mut buf = [0u8; CODE_LENGTH];
    let _ = SystemRandom::new().fill(&mut buf);
    buf.iter().map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char).collect()
}

fn tag(id: Option<&str>) -> String {
    id.filter(|s| !s.is_empty()).map_or_else(|| "?".into(), |s| s.chars().take(6).collect())
}

fn format_time(sec: f64) -> String {
    let total = sec.max(0.0).round() as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn since(at: Option<f64>, now_ms: f64) -> f64 {
    at.map_or(f64::INFINITY, |t| now_ms - t)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartyStatus {
    Connecting,
    Live,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionEvent {
    Joined,
    Error { setup: bool },
    Closed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Playback {
    pub timeline: Timeline,
    /// Monotonic clock ms when `timeline.position` was current locally.
    pub at_ms: f64,
}

impl Playback {
    pub fn expected_position(&self, now_ms: f64) -> f64 {
        if self.timeline.paused || self.timeline.held {
            self.timeline.position
        } else {
            self.timeline.position + (now_ms - self.at_ms) / 1000.0
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub presence: PartyPresence,
    pub lost: bool,
    pub reconnecting: bool,
}

impl Member {
    pub fn from_presence(p: PartyPresence) -> Self {
        Self { presence: p, lost: false, reconnecting: false }
    }

    pub fn id(&self) -> &str {
        &self.presence.id
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemberStatus {
    Disconnected,
    Reconnecting,
    Away,
    Loading,
    Buffering,
    Paused,
    Watching,
}

impl MemberStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Disconnected => "Disconnected",
            Self::Reconnecting => "Reconnecting",
            Self::Away => "Away",
            Self::Loading => "Loading",
            Self::Buffering => "Buffering",
            Self::Paused => "Paused",
            Self::Watching => "Watching",
        }
    }
}

pub fn member_status(m: &Member, playback: Option<&Playback>) -> MemberStatus {
    if m.lost {
        MemberStatus::Disconnected
    } else if m.reconnecting {
        MemberStatus::Reconnecting
    } else if m.presence.away {
        MemberStatus::Away
    } else if m.presence.waiting {
        MemberStatus::Loading
    } else if m.presence.buffering {
        MemberStatus::Buffering
    } else if playback.is_some_and(|p| p.timeline.paused) {
        MemberStatus::Paused
    } else {
        MemberStatus::Watching
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartyNote {
    pub id: u64,
    pub who: Option<Member>,
    pub text: String,
    pub system: bool,
    pub expires_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemberPosition {
    pub video_id: String,
    pub position: f64,
    pub paused: bool,
    pub stalled: Option<bool>,
    pub length: Option<f64>,
    pub at_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartyReaction {
    pub id: u64,
    pub from: String,
    pub who: Option<Member>,
    pub emoji: String,
    pub expires_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartyChatMessage {
    pub id: String,
    pub from: String,
    pub who: Option<Member>,
    pub text: String,
    pub at_wall_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartyExit {
    pub id: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartyState {
    pub code: String,
    pub status: PartyStatus,
    pub error: Option<String>,
    pub me: String,
    pub host_id: Option<String>,
    pub members: Vec<Member>,
    pub playback: Option<Playback>,
    pub notes: Vec<PartyNote>,
    pub reactions: Vec<PartyReaction>,
    pub chat: Vec<PartyChatMessage>,
    pub rules: RoomRules,
    pub knocking: bool,
    pub knockers: Vec<Member>,
    pub positions: HashMap<String, MemberPosition>,
    pub quiet: bool,
    pub resync: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ActPatch {
    pub media: Option<PartyMedia>,
    pub paused: Option<bool>,
    pub held: Option<bool>,
    pub position: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct RulesPatch {
    pub host: Option<Option<String>>,
    pub locked: Option<bool>,
    pub control: Option<RoomControl>,
    pub wait: Option<bool>,
    pub stall: Option<bool>,
    pub approve: Option<bool>,
    pub out: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RoomEffect {
    Send(Value),
    Track(PartyPresence),
    Reconnect,
    Close,
    Joined,
    JoinFailed(String),
}

#[derive(Debug, Clone)]
struct MissingEntry {
    member: Member,
    since: f64,
}

#[derive(Debug, Clone)]
struct AnsweredEntry {
    at: f64,
    refuse: Option<Refusal>,
}

// Charge actual held time across peers and episode changes. The deadline
// belongs to the room, so another slow member cannot extend a running hold.
#[derive(Default)]
struct HoldBudget {
    completed: VecDeque<(f64, f64)>,
    active: Option<(f64, f64)>,
}

impl HoldBudget {
    fn due(&self, now: f64) -> bool {
        self.active.is_some_and(|(_, until)| now >= until)
    }

    fn end(&mut self, now: f64) {
        if let Some((start, _)) = self.active.take() {
            self.record(start, now);
        }
    }

    fn record(&mut self, start: f64, end: f64) {
        let end = end.max(start);
        let cutoff = end - STALL_WINDOW_MS;
        self.completed.retain(|&(_, e)| e > cutoff);
        self.completed.push_back((start, end));
    }

    fn adopt(&mut self, start: f64, now: f64, cap: f64, budget: f64) {
        if self.active.is_some() {
            return;
        }
        let cutoff = now - STALL_WINDOW_MS;
        self.completed.retain(|&(_, end)| end > cutoff);
        let used: f64 = self.completed.iter().map(|&(s, e)| e - s.max(cutoff)).sum();
        let allowance = (budget - used).min(cap);
        let until = start + allowance;
        if allowance >= STALL_SETTLE_MS && now < until {
            self.active = Some((start, until));
        } else {
            self.record(start, now);
        }
    }

    fn update(&mut self, now: f64, requested: bool, cap: f64, budget: f64, cooldown: f64) -> bool {
        let cutoff = now - STALL_WINDOW_MS;
        self.completed.retain(|&(_, end)| end > cutoff);
        if !requested || self.due(now) {
            self.end(now);
            return false;
        }
        if self.active.is_some() {
            return true;
        }
        if self.completed.back().is_some_and(|&(_, end)| now - end < cooldown) {
            return false;
        }
        let used: f64 = self.completed.iter().map(|&(start, end)| end - start.max(cutoff)).sum();
        let allowance = (budget - used).min(cap);
        if allowance < STALL_SETTLE_MS {
            return false;
        }
        self.active = Some((now, now + allowance));
        true
    }
}

#[derive(Default)]
struct RoomRuntime {
    rtts: Vec<f64>,
    place_in_line: bool,
    waiting_since: HashMap<String, f64>,
    stall_since: HashMap<String, f64>,
    presence_at: HashMap<String, f64>,
    loading_budget: HoldBudget,
    stall_budget: HoldBudget,
    held_at: Option<(f64, bool)>,
    /// When the host last said that the hold goes on.
    hold_heard: f64,
    /// Who was there when the video began, and did not say yet that it is ready.
    awaited: HashSet<String>,
    /// This video was held for its start already.
    was_gated: bool,
    /// When this host last began or ended a hold.
    hold_told: Option<f64>,
    /// The host does not want to wait for the start of this video.
    starts_anyway: bool,
    goes_on_until: Option<f64>,
    /// The host this one stands in for, and since when they are back.
    stands_in_for: Option<String>,
    returned_at: Option<f64>,
    denied_keys: HashMap<String, f64>,
    local_release: bool,
    hold_cooldown_until: Option<f64>,
    rejected: HashMap<String, u64>,
    media_since: f64,
    last_tick_now: Option<f64>,
    last_tick_wall: Option<f64>,
    last_echo_at: Option<f64>,
    disconnected_since: Option<f64>,
    resync_origin: bool,
    origin_raw: Option<(f64, String, f64)>,
    reconnect_at: Option<f64>,
    reconnect_attempt: u32,
    live_since: Option<f64>,
    recovering_until: Option<f64>,
    hello_reply_at: Option<f64>,
    last_reply: Option<f64>,
    early_rules: HashMap<String, RoomRules>,
    stall_holds: HashMap<String, Vec<f64>>,
    join_timeout_at: Option<f64>,
    presence_seen: bool,
    early_relay: Option<Value>,
    listed: Vec<Member>,
    missing: HashMap<String, MissingEntry>,
    stale_since: Option<f64>,
    ghosts: HashSet<String>,
    left: HashMap<String, (f64, Option<f64>)>,
    room_seen: bool,
    heard: HashMap<String, f64>,
    pinged: HashMap<String, u64>,
    asked: HashMap<String, f64>,
    last_renew: Option<f64>,
    unanswered: u32,
    last_hello: Option<f64>,
    join_started: f64,
    last_answer: Option<f64>,
    answered: HashMap<String, AnsweredEntry>,
    rules_by: String,
    entry_sent: Vec<f64>,
    pending_entry_at: Option<f64>,
    unconfirmed: u32,
    sent_seq: u64,
    admitted: HashSet<String>,
    known: HashMap<String, Member>,
    next_ping_at: Option<f64>,
    next_heartbeat_at: Option<f64>,
    repair_at: Option<f64>,
    repair_remaining: u8,
    repair_no: Option<TimelineRef>,
    next_rules_heartbeat_at: Option<f64>,
    last_rules_sent_v: u64,
    paused_hb_sent_v: Option<u64>,
    next_duty_at: Option<f64>,
}

/// Pure deterministic Watch Party room state machine.
#[derive(Default)]
pub struct PartyRoom {
    state: Option<PartyState>,
    self_member: Option<PartyPresence>,
    pending_join: bool,
    note_id: u64,
    reaction_id: u64,
    last_reaction_at: Option<f64>,
    quiet: bool,
    exit: Option<PartyExit>,
    exit_id: u64,
    last_control_note: Option<f64>,
    state_rev: u64,
    logs: VecDeque<String>,
    log_start_ms: f64,
    rt: RoomRuntime,
}

impl PartyRoom {
    pub fn new() -> Self {
        Self::default()
    }

    /// Monotonic revision bumped whenever user-visible [`PartyState`] or [`PartyExit`] mutates.
    pub fn state_rev(&self) -> u64 {
        self.state_rev
    }

    fn bump_rev(&mut self) {
        self.state_rev = self.state_rev.wrapping_add(1);
    }

    pub fn state(&self) -> Option<&PartyState> {
        self.state.as_ref()
    }

    pub fn exit(&self) -> Option<&PartyExit> {
        self.exit.as_ref()
    }

    pub fn dismiss_exit(&mut self) {
        if self.exit.take().is_some() {
            self.bump_rev();
        }
    }

    pub fn expected_position(&self, now_ms: f64) -> Option<f64> {
        self.state.as_ref()?.playback.as_ref().map(|p| p.expected_position(now_ms))
    }

    pub fn party_position(&self, video_id: &str, now_ms: f64) -> Option<f64> {
        let p = self.state.as_ref()?.playback.as_ref()?;
        (p.timeline.media.video_id == video_id).then(|| p.expected_position(now_ms))
    }

    pub fn behind(&self, member_id: &str, now_ms: f64) -> Option<f64> {
        let st = self.state.as_ref()?;
        let p = st.playback.as_ref()?;
        let at = st
            .positions
            .get(member_id)
            .filter(|a| a.video_id == p.timeline.media.video_id && now_ms - a.at_ms < LIVE_MS)?;
        let theirs = if at.paused || p.timeline.paused || p.timeline.held {
            at.position
        } else {
            at.position + (now_ms - at.at_ms) / 1000.0
        };
        let gap = p.expected_position(now_ms) - theirs;
        (gap > BEHIND_SHOWN).then_some(gap)
    }

    fn say(&mut self, now_ms: f64, line: impl Into<String>) {
        let elapsed = (now_ms - self.log_start_ms).max(0.0) / 1000.0;
        if self.logs.len() >= 250 {
            self.logs.pop_front();
        }
        self.logs.push_back(format!("[{elapsed:6.1}s] {}", line.into()));
    }

    pub fn party_log(&self, about: &[String]) -> String {
        let mut lines = about.to_vec();
        if let Some(st) = &self.state {
            let rtt = self
                .rt
                .rtts
                .iter()
                .copied()
                .reduce(f64::min)
                .map_or_else(|| "not measured".into(), |r| format!("{} ms", r.round() as i64));
            lines.push(format!(
                "Now: me {}, host {}, {:?}{}; round trip {rtt}",
                tag(Some(&st.me)),
                tag(st.host_id.as_deref()),
                st.status,
                if st.knocking { ", knocking" } else { "" }
            ));
            let members: Vec<String> = st
                .members
                .iter()
                .map(|m| format!("{} {}", tag(Some(m.id())), member_status(m, st.playback.as_ref()).as_str()))
                .collect();
            lines.push(format!("Members: {}", members.join(", ")));
            if let Some(p) = &st.playback {
                lines.push(format!("Timeline: {}", describe_timeline(&p.timeline)));
            }
        } else {
            lines.push("Now: not in a party".into());
        }
        lines.extend(self.logs.iter().cloned());
        lines.join("\n")
    }

    fn my_lag(&self) -> f64 {
        // Lowest recent RTT isolates minimum propagation delay so earliest-origin
        // tightening never double-counts queueing spikes.
        self.rt.rtts.iter().copied().reduce(f64::min).map_or(0.08, |m| (m / 2000.0).min(2.0))
    }

    fn is_host(&self) -> bool {
        matches!((&self.state, &self.self_member), (Some(st), Some(me)) if !st.knocking && st.host_id.as_deref() == Some(me.id.as_str()))
    }

    fn is_host_id(&self, id: &str) -> bool {
        self.state.as_ref().and_then(|s| s.host_id.as_deref()) == Some(id)
    }

    fn is_live(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.status == PartyStatus::Live)
    }

    fn is_out(&self, id: &str) -> bool {
        self.state.as_ref().is_some_and(|s| s.rules.out.iter().any(|o| o == id))
    }

    fn in_room(&self, id: &str) -> bool {
        self.state.as_ref().is_some_and(|st| st.members.iter().any(|m| m.id() == id))
    }

    fn active_me_id(&self) -> Option<String> {
        let (st, me) = (self.state.as_ref()?, self.self_member.as_ref()?);
        (!st.knocking).then(|| me.id.clone())
    }

    fn host_me_id(&self) -> Option<String> {
        self.is_host().then(|| self.self_member.as_ref().map(|m| m.id.clone())).flatten()
    }

    fn state_member(&self, id: &str) -> Option<Member> {
        self.state.as_ref().and_then(|s| s.members.iter().find(|m| m.id() == id).cloned())
    }

    fn find_member(&self, id: &str) -> Option<Member> {
        self.state_member(id)
            .or_else(|| self.self_member.as_ref().filter(|m| m.id == id).cloned().map(Member::from_presence))
    }

    fn init_session(
        &mut self,
        code: String,
        me: PartyPresence,
        playback: Option<Playback>,
        now_ms: f64,
        log_line: String,
    ) {
        let knocking = me.knock;
        let me_id = me.id.clone();
        self.self_member = Some(me.clone());
        self.exit = None;
        self.last_control_note = None;
        self.last_reaction_at = None;
        self.rt.last_tick_now = Some(now_ms);
        self.rt.media_since = now_ms;
        self.rt.sent_seq = 0;
        self.logs.clear();
        self.log_start_ms = now_ms;
        self.say(now_ms, log_line);
        self.state = Some(PartyState {
            code,
            status: PartyStatus::Connecting,
            error: None,
            me: me_id.clone(),
            host_id: (!knocking).then_some(me_id.clone()),
            members: vec![Member::from_presence(me)],
            playback,
            notes: Vec::new(),
            reactions: Vec::new(),
            chat: Vec::new(),
            rules: RoomRules {
                v: u64::from(!knocking),
                host: (!knocking).then_some(me_id),
                stall: !knocking,
                ..RoomRules::default()
            },
            knocking,
            knockers: Vec::new(),
            positions: HashMap::new(),
            quiet: self.quiet,
            resync: 0,
        });
        self.rt.unanswered = 0;
        self.rt.next_ping_at = Some(now_ms + PING_MS);
        self.rt.next_heartbeat_at = Some(now_ms + HEARTBEAT_MS);
        self.rt.next_rules_heartbeat_at = Some(now_ms + RULES_HEARTBEAT_MS);
        self.rt.last_rules_sent_v = 0;
        self.rt.paused_hb_sent_v = None;
        self.rt.next_duty_at = Some(now_ms + DUTY_MS);
        self.bump_rev();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_party(
        &mut self,
        code: Option<String>,
        member_id: String,
        name: String,
        avatar: String,
        media: PartyMedia,
        position: f64,
        paused: bool,
        now_ms: f64,
    ) -> (String, Vec<RoomEffect>) {
        let mut effects = self.leave_party(now_ms);
        let code = code.map(|c| normalize_code(&c)).filter(|c| c.len() == CODE_LENGTH).unwrap_or_else(generate_code);
        let position = if position.is_finite() { position.clamp(0.0, POSITION_MAX) } else { 0.0 };
        let tl = Timeline { v: 1, by: member_id.clone(), media, paused, held: false, position, lag: 0.0 };
        self.rt.rules_by = member_id.clone();
        let log_line = format!("started a party as {}; {}", tag(Some(&member_id)), describe_timeline(&tl));
        let me = new_presence(member_id, name, avatar, 0.0, false);
        self.init_session(code.clone(), me, Some(Playback { timeline: tl, at_ms: now_ms }), now_ms, log_line);
        effects.shrink_to_fit();
        (code, effects)
    }

    pub fn join_party(
        &mut self,
        input_code: &str,
        member_id: String,
        name: String,
        avatar: String,
        now_ms: f64,
        wall_ms: f64,
    ) -> Result<(String, Vec<RoomEffect>), String> {
        let code = normalize_code(input_code);
        if code.len() != CODE_LENGTH {
            return Err("Party codes are 6 letters and numbers.".into());
        }
        if self.state.as_ref().is_some_and(|s| s.code == code) {
            return Ok((code, Vec::new()));
        }
        let effects = self.leave_party(now_ms);
        let log_line = format!("joining as {}", tag(Some(&member_id)));
        let me = new_presence(member_id, name, avatar, wall_ms, true);
        self.init_session(code.clone(), me, None, now_ms, log_line);
        self.rt.last_tick_wall = Some(wall_ms);
        self.rt.place_in_line = true;
        self.pending_join = true;
        self.rt.join_started = now_ms;
        self.rt.join_timeout_at = Some(now_ms + JOIN_TIMEOUT_MS);
        Ok((code, effects))
    }

    pub fn leave_party(&mut self, now_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        if let Some(me) = self.self_member.take() {
            self.say(now_ms, "left the party");
            effects.push(RoomEffect::Send(json!({ "t": "bye", "from": me.id })));
            effects.push(RoomEffect::Close);
        }
        self.rt = RoomRuntime::default();
        if std::mem::take(&mut self.pending_join) {
            effects.push(RoomEffect::JoinFailed("Left the party.".into()));
        }
        if self.state.take().is_some() {
            self.bump_rev();
        }
        effects
    }

    fn exit_with(&mut self, text: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        self.say(now_ms, format!("out of the party: {text}"));
        effects.extend(self.leave_party(now_ms));
        self.exit_id += 1;
        self.exit = Some(PartyExit { id: self.exit_id, text: text.to_owned() });
        self.bump_rev();
    }

    pub fn handle_connection(&mut self, event: ConnectionEvent, detail: Option<&str>, now_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        if self.state.is_none() || self.self_member.is_none() {
            return effects;
        }
        match event {
            ConnectionEvent::Closed => {
                let suffix = detail.filter(|s| !s.is_empty()).map_or(String::new(), |m| format!(" ({m})"));
                self.reopen(&format!("connection: closed by the server{suffix}: reconnecting"), now_ms, &mut effects);
            }
            ConnectionEvent::Error { setup } => {
                self.say(
                    now_ms,
                    format!("connection: error{}", if setup { " (the server refuses watch parties)" } else { "" }),
                );
                if self.pending_join && setup {
                    self.fail_join(NOT_SET_UP, now_ms, &mut effects);
                    return effects;
                }
                if !setup {
                    self.reopen("transient channel error", now_ms, &mut effects);
                    return effects;
                }
                self.rt.reconnect_at = None;
                effects.push(RoomEffect::Close);
                let mut changed = false;
                if let Some(st) = &mut self.state {
                    let next_err = Some(NOT_SET_UP.to_owned());
                    if st.status != PartyStatus::Error || st.error != next_err {
                        st.status = PartyStatus::Error;
                        st.error = next_err;
                        changed = true;
                    }
                }
                if changed {
                    self.bump_rev();
                }
            }
            ConnectionEvent::Joined => {
                self.say(now_ms, "connection: joined");
                let disc_outage = self.rt.disconnected_since.take().map_or(0.0, |at| now_ms - at);
                let echo_outage = self.rt.last_echo_at.map_or(0.0, |at| now_ms - at);
                if disc_outage >= LIVE_MS - 2_000.0 || (disc_outage > 0.0 && echo_outage >= LIVE_MS - 2_000.0) {
                    self.rt.recovering_until = Some(now_ms + GHOST_MS);
                    self.rt.resync_origin = true;
                }
                self.rt.unanswered = 0;
                self.rt.unconfirmed = 0;
                self.rt.reconnect_at = None;
                self.rt.live_since = Some(now_ms);
                self.rt.next_ping_at = Some(now_ms + PING_MS);
                self.rt.entry_sent.clear();
                self.rt.pending_entry_at = Some(now_ms);
                self.rt.rtts.clear();
                for m in &self.rt.listed {
                    let entry = self.rt.heard.entry(m.id().to_owned()).or_insert(0.0);
                    *entry = entry.max(now_ms);
                }
                if !self.rt.ghosts.is_empty() {
                    self.rt.ghosts.clear();
                    self.refresh_members(now_ms);
                }
                let mut changed = false;
                if let Some(st) = &mut self.state {
                    if st.status != PartyStatus::Live || st.error.is_some() {
                        st.status = PartyStatus::Live;
                        st.error = None;
                        changed = true;
                    }
                }
                if changed {
                    self.bump_rev();
                }
                self.flush_pending_entry(now_ms, &mut effects);
                self.send_ping(now_ms, &mut effects);
                self.send_hello(now_ms, &mut effects);
            }
        }
        effects
    }

    pub fn party_act(&mut self, patch: ActPatch, now_ms: f64, wall_ms: f64) -> (bool, Vec<RoomEffect>) {
        let mut effects = Vec::new();
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else { return (false, effects) };
        let Some(cur) = st.playback.as_ref().filter(|_| !st.knocking) else { return (false, effects) };
        if st.rules.control == RoomControl::Host && st.host_id.as_deref() != Some(me.id.as_str()) {
            let tried = patch.paused.is_some()
                || patch.position.is_some()
                || patch.media.as_ref().is_some_and(|m| m.video_id != cur.timeline.media.video_id);
            if tried && since(self.last_control_note, now_ms) > NOTE_MS {
                self.last_control_note = Some(now_ms);
                self.push_note(None, "Only the host controls playback in this party.", true, now_ms);
            }
            return (false, effects);
        }
        let switched = patch.media.as_ref().is_some_and(|m| m.video_id != cur.timeline.media.video_id);
        let position = patch.position.unwrap_or_else(|| if switched { 0.0 } else { cur.expected_position(now_ms) });
        if !position.is_finite() || !now_ms.is_finite() {
            return (false, effects);
        }
        let paused = patch.paused.unwrap_or(cur.timeline.paused);
        let mut v = cur.timeline.v + 1;
        if self.rt.rejected.get(&me.id).copied() == Some(v) {
            v += 1;
        }
        let next = Timeline {
            // A refusal rebases the next edit on the accepted timeline, regardless
            // of how many edits we made during a partition.
            v,
            by: me.id.clone(),
            media: patch.media.unwrap_or_else(|| cur.timeline.media.clone()),
            paused,
            held: !paused && patch.held.unwrap_or(!switched && cur.timeline.held),
            position: position.clamp(0.0, POSITION_MAX),
            lag: self.my_lag(),
        };
        let me_id = me.id.clone();
        if switched {
            self.reset_media(now_ms);
        }
        self.install_playback(Playback { timeline: next.clone(), at_ms: now_ms }, now_ms);
        self.say(now_ms, format!("sent {}", describe_timeline(&next)));
        effects.push(RoomEffect::Send(json!({ "t": "state", "from": me_id, "tl": next })));
        self.host_duty(now_ms, wall_ms, &mut effects);
        (true, effects)
    }

    /// Says which account this is, so that somebody who was removed can't just come back.
    pub fn identify(&mut self, key: Option<String>) {
        if let Some(me) = &mut self.self_member {
            me.who = key;
            if let Some(own) = self.state.as_mut().and_then(|st| st.members.iter_mut().find(|m| m.id() == me.id)) {
                own.presence.who.clone_from(&me.who);
            }
        }
    }

    fn was_removed(&self, m: &PartyPresence) -> bool {
        self.state.as_ref().is_some_and(|st| m.who.as_ref().is_some_and(|who| st.rules.out.contains(who)))
    }

    /// Only the host can end the wait at the door, however long that takes them.
    fn awaits_host(&self) -> bool {
        let Some(st) = self.state.as_ref().filter(|st| st.knocking && st.rules.v > 0 && st.host_id.is_some()) else {
            return false;
        };
        st.rules.approve || self.self_member.as_ref().is_some_and(|me| self.was_removed(me))
    }

    /// Who the room is held for, other than this one.
    pub fn waits_for(&self, now_ms: f64) -> Vec<Member> {
        let Some(st) = &self.state else { return Vec::new() };
        if !st.playback.as_ref().is_some_and(|p| p.timeline.held && !p.timeline.paused) {
            return Vec::new();
        }
        let is_late = |m: &&Member| {
            m.id() != st.me && !m.lost && !m.presence.away && (self.is_waiting(m, now_ms) || self.is_stalled(m, now_ms))
        };
        st.members.iter().filter(is_late).cloned().collect()
    }

    /// Goes on without whoever still loads.
    pub fn start_now(&mut self, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        if self.is_host() {
            self.rt.starts_anyway = true;
            self.rt.goes_on_until = Some(now_ms + GO_ON_MS);
            self.host_duty(now_ms, wall_ms, &mut effects);
        }
        effects
    }

    /// How many seconds longer the version of a member is than that of the host, if it is another one.
    pub fn length_gap(&self, id: &str) -> Option<f64> {
        let st = self.state.as_ref()?;
        let length = |id: &str| st.positions.get(id)?.length;
        let gap = length(id)? - length(st.host_id.as_deref()?)?;
        (gap.abs() > SAME_LENGTH).then_some(gap)
    }

    fn is_loading_hold(&self, now_ms: f64) -> bool {
        let Some(st) = &self.state else { return false };
        if !st.rules.stall {
            return true;
        }
        if !st.rules.wait {
            return false;
        }
        if st.members.iter().any(|m| m.presence.waiting && !m.presence.away && !m.lost) {
            return true;
        }
        if st.members.iter().any(|m| !m.presence.waiting && !m.presence.away && !m.lost && self.is_stalled(m, now_ms)) {
            return false;
        }
        now_ms - self.rt.media_since < LOADING_HOLD_MAX_MS
    }

    fn resolve_hold_kind(&self, loading: bool) -> bool {
        match &self.state {
            Some(st) if st.rules.v > 0 && st.rules.wait && !st.rules.stall => true,
            Some(st) if st.rules.v > 0 && !st.rules.wait && st.rules.stall => false,
            _ => loading,
        }
    }

    fn record_hold_cooldown(&mut self, end_ms: f64) {
        let cd = end_ms + LOADING_COOLDOWN_MS;
        self.rt.hold_cooldown_until = Some(self.rt.hold_cooldown_until.map_or(cd, |c| c.max(cd)));
    }

    fn record_observed_hold(&mut self, start: f64, end: f64, loading: bool) {
        if self.resolve_hold_kind(loading) {
            self.rt.loading_budget.record(start, end);
        } else {
            self.rt.stall_budget.record(start, end);
        }
        self.record_hold_cooldown(end.max(start));
    }

    fn expire_hold(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        // A host without a line can't end the hold for anybody but themselves.
        if self.is_host() && self.is_live() {
            self.rt.hold_heard = now_ms;
            return;
        }
        let Some((start, loading)) = self.rt.held_at else { return };
        if now_ms - start.max(self.rt.hold_heard) < HOLD_LEASE_MS {
            return;
        }
        let released = self.state.as_mut().and_then(|st| st.playback.as_mut()).is_some_and(|p| {
            if !p.timeline.held {
                return false;
            }
            p.timeline.held = false;
            p.at_ms = now_ms;
            true
        });
        self.rt.held_at = None;
        if !released {
            return;
        }
        self.rt.local_release = true;
        self.record_observed_hold(start, now_ms, loading);
        self.rt.origin_raw = None;
        self.say(now_ms, "hold lease expired locally: resuming");
        self.bump_rev();
        if self.is_live() && self.rt.last_hello != Some(now_ms) {
            self.send_hello(now_ms, effects);
        }
    }

    fn install_playback(&mut self, playback: Playback, now_ms: f64) {
        let (prev_held, video_changed, newer_rev) = match self.state.as_ref().and_then(|s| s.playback.as_ref()) {
            Some(prev) => (
                prev.timeline.held,
                prev.timeline.media.video_id != playback.timeline.media.video_id,
                playback.timeline.v != prev.timeline.v || playback.timeline.by != prev.timeline.by,
            ),
            None => (false, false, true),
        };
        if newer_rev || playback.timeline.held {
            self.rt.local_release = false;
        }
        let is_host = self.is_host();
        if !playback.timeline.held || video_changed {
            if let Some((start, loading)) = self.rt.held_at.take() {
                if !is_host
                    && prev_held
                    && self.rt.loading_budget.active.is_none()
                    && self.rt.stall_budget.active.is_none()
                {
                    self.record_observed_hold(start, now_ms, loading);
                }
            }
        }
        if playback.timeline.held && self.rt.held_at.is_none() {
            let loading = if self.rt.loading_budget.active.is_some() {
                true
            } else if self.rt.stall_budget.active.is_some() {
                false
            } else {
                self.is_loading_hold(now_ms)
            };
            self.rt.held_at = Some((now_ms, loading));
        }
        if playback.timeline.held {
            self.rt.hold_heard = now_ms;
            let soon = now_ms + HOLD_HEARTBEAT_MS;
            self.rt.next_heartbeat_at = Some(self.rt.next_heartbeat_at.map_or(soon, |at| at.min(soon)));
        }
        if let Some(st) = &mut self.state {
            st.playback = Some(playback);
        }
        self.rt.paused_hb_sent_v = None;
        self.rt.resync_origin = false;
        self.rt.origin_raw = None;
        self.rt.repair_at = Some(now_ms + 600.0);
        self.rt.repair_remaining = 3;
        self.rt.repair_no = None;
        self.bump_rev();
    }

    fn reset_media(&mut self, now_ms: f64) {
        self.rt.media_since = now_ms;
        self.rt.waiting_since.clear();
        self.rt.stall_since.clear();
        self.rt.loading_budget.end(now_ms);
        self.rt.stall_budget.end(now_ms);
        (self.rt.was_gated, self.rt.starts_anyway) = (false, false);
        if let Some(st) = &mut self.state {
            st.positions.clear();
            self.rt.awaited = st
                .members
                .iter()
                .filter(|m| m.id() != st.me && !m.lost && !m.presence.away)
                .map(|m| m.id().to_owned())
                .collect();
        }
        // Whoever still loaded the last video says so again, or nobody would know that it is about this one.
        if self.self_member.as_ref().is_some_and(|me| me.waiting && !me.away) {
            if let Some(me) = &mut self.self_member {
                me.seq += 1;
            }
            self.schedule_entry(SETTLE_MS, now_ms);
        }
    }

    fn set_presence(&mut self, now_ms: f64, update: impl FnOnce(&mut PartyPresence) -> bool) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        let buffering = self.self_member.as_ref().is_some_and(|m| m.buffering);
        if self.self_member.as_mut().is_some_and(update) {
            if let Some(m) = &mut self.self_member {
                m.seq += 1;
                if buffering && !m.buffering {
                    self.rt.pending_entry_at = Some(now_ms);
                }
            }
            self.schedule_entry(SETTLE_MS, now_ms);
            self.refresh_members(now_ms);
            self.flush_pending_entry(now_ms, &mut effects);
        }
        effects
    }

    pub fn set_waiting(&mut self, waiting: bool, now_ms: f64) -> Vec<RoomEffect> {
        self.set_presence(now_ms, |m| std::mem::replace(&mut m.waiting, waiting) != waiting)
    }

    pub fn set_buffering(&mut self, buffering: bool, now_ms: f64) -> Vec<RoomEffect> {
        self.set_presence(now_ms, |m| std::mem::replace(&mut m.buffering, buffering) != buffering)
    }

    pub fn set_away(&mut self, away: bool, now_ms: f64) -> Vec<RoomEffect> {
        self.set_presence(now_ms, |m| {
            let changed = std::mem::replace(&mut m.away, away) != away;
            if changed && away {
                m.waiting = false;
                m.buffering = false;
            }
            changed
        })
    }

    pub fn report_position(
        &self,
        video_id: &str,
        position: f64,
        paused: bool,
        stalled: bool,
        length: Option<f64>,
    ) -> Vec<RoomEffect> {
        let Some(me_id) = self.active_me_id() else { return Vec::new() };
        if !position.is_finite() {
            return Vec::new();
        }
        let mut msg = json!({
            "t": "at", "from": me_id, "videoId": video_id, "position": position,
            "paused": paused, "lag": self.my_lag(), "stalled": stalled
        });
        if let Some(length) = length.filter(|n| n.is_finite() && *n >= 1.0) {
            msg["length"] = json!(length);
        }
        vec![RoomEffect::Send(msg)]
    }

    pub fn send_reaction(&mut self, emoji: &str, now_ms: f64) -> (bool, Vec<RoomEffect>) {
        let Some(from) = self.active_me_id() else { return (false, Vec::new()) };
        if !PARTY_REACTIONS.contains(&emoji) || since(self.last_reaction_at, now_ms) < REACTION_COOLDOWN_MS {
            return (false, Vec::new());
        }
        self.last_reaction_at = Some(now_ms);
        self.push_reaction(&from, emoji, now_ms);
        (true, vec![RoomEffect::Send(json!({ "t": "react", "from": from, "emoji": emoji }))])
    }

    pub fn send_chat(&mut self, raw: &str, msg_id: String, wall_ms: f64) -> (bool, Vec<RoomEffect>) {
        let Some(from) = self.active_me_id() else { return (false, Vec::new()) };
        let Some(text) = clean_text(raw, 240) else { return (false, Vec::new()) };
        self.push_chat(msg_id.clone(), &from, text.clone(), wall_ms);
        (true, vec![RoomEffect::Send(json!({ "t": "chat", "from": from, "id": msg_id, "text": text }))])
    }

    pub fn sync_now(&mut self) {
        if let Some(st) = &mut self.state {
            st.resync += 1;
            self.bump_rev();
        }
    }

    pub fn sync_everyone(&mut self, position: Option<f64>, now_ms: f64, wall_ms: f64) -> (bool, Vec<RoomEffect>) {
        if !self.is_host() {
            return (false, Vec::new());
        }
        let patch = ActPatch { position: position.filter(|p| p.is_finite()), ..Default::default() };
        let (ok, effects) = self.party_act(patch, now_ms, wall_ms);
        if ok {
            let who = self.self_member.clone().map(Member::from_presence);
            self.push_note(who, "synced everyone", false, now_ms);
        }
        (ok, effects)
    }

    pub fn set_quiet(&mut self, on: bool) {
        let changed = self.quiet != on;
        self.quiet = on;
        if let Some(st) = &mut self.state {
            st.quiet = on;
        }
        if changed {
            self.bump_rev();
        }
    }

    pub fn set_rules(&mut self, patch: RulesPatch, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        // Whoever makes the rules is the host for good, and stands in for nobody.
        self.rt.stands_in_for = None;
        self.apply_rules(patch, now_ms, wall_ms)
    }

    fn apply_rules(&mut self, patch: RulesPatch, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let Some(me_id) = self.host_me_id() else { return Vec::new() };
        let Some(st) = &mut self.state else { return Vec::new() };
        let mut next = st.rules.clone();
        next.v += 1;
        next.host = patch.host.unwrap_or(next.host);
        next.locked = patch.locked.unwrap_or(next.locked);
        next.control = patch.control.unwrap_or(next.control);
        next.wait = patch.wait.unwrap_or(next.wait);
        next.stall = patch.stall.unwrap_or(next.stall);
        next.approve = patch.approve.unwrap_or(next.approve);
        next.out = patch.out.unwrap_or(next.out);
        if next.out.len() > OUT_MAX {
            next.out.drain(..next.out.len() - OUT_MAX);
        }
        if !next.locked {
            self.rt.answered.retain(|_, a| a.refuse != Some(Refusal::Locked));
        }
        self.rt.rules_by = me_id.clone();
        self.rt.last_rules_sent_v = next.v;
        self.rt.next_rules_heartbeat_at = Some(now_ms + RULES_HEARTBEAT_MS);
        st.rules = next.clone();
        self.bump_rev();
        self.say(now_ms, format!("rules v{} by {}", next.v, tag(Some(&me_id))));
        let mut effects = vec![RoomEffect::Send(json!({ "t": "rules", "from": me_id, "rules": next }))];
        self.refresh_members(now_ms);
        self.host_duty(now_ms, wall_ms, &mut effects);
        effects
    }

    pub fn make_host(&mut self, id: &str, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        if self.state.as_ref().is_some_and(|st| st.members.iter().any(|m| m.id() == id && !m.lost)) {
            self.set_rules(RulesPatch { host: Some(Some(id.to_owned())), ..Default::default() }, now_ms, wall_ms)
        } else {
            Vec::new()
        }
    }

    pub fn kick(&mut self, id: &str, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let Some(me_id) = self.host_me_id().filter(|me| me != id) else { return Vec::new() };
        let who = self.state_member(id);
        let mut out: Vec<String> = self
            .state
            .as_ref()
            .map(|st| st.rules.out.iter().filter(|o| o.as_str() != id).cloned().collect())
            .unwrap_or_default();
        out.push(id.to_owned());
        // The account has to ask from now on. Others who use the same one stay.
        let key = who.as_ref().and_then(|m| m.presence.who.clone()).filter(|key| {
            !out.contains(key)
                && self
                    .state
                    .as_ref()
                    .is_some_and(|st| !st.members.iter().any(|m| m.id() != id && m.presence.who.as_ref() == Some(key)))
        });
        out.extend(key);
        if out.len() > OUT_MAX {
            out = out.split_off(out.len() - OUT_MAX);
        }
        let mut effects = vec![RoomEffect::Send(json!({ "t": "kick", "from": me_id, "to": id }))];
        effects.extend(self.set_rules(RulesPatch { out: Some(out), ..Default::default() }, now_ms, wall_ms));
        if let Some(w) = who {
            self.push_note(Some(w), "was removed", false, now_ms);
        }
        effects
    }

    /// Lets somebody in, also one who was removed before.
    pub fn welcome(&mut self, id: &str, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let mut effects = self.admit(id, now_ms);
        let key = self.rt.known.get(id).filter(|m| self.was_removed(&m.presence)).and_then(|m| m.presence.who.clone());
        if let (Some(key), Some(st)) = (key, &self.state) {
            let out = st.rules.out.iter().filter(|o| **o != key).cloned().collect();
            effects.extend(self.apply_rules(RulesPatch { out: Some(out), ..Default::default() }, now_ms, wall_ms));
        }
        effects
    }

    fn admit(&mut self, id: &str, now_ms: f64) -> Vec<RoomEffect> {
        let Some(me_id) = self.host_me_id() else { return Vec::new() };
        if !self.rt.answered.contains_key(id) && self.rt.answered.len() >= MAX_PEERS {
            return Vec::new();
        }
        self.rt.answered.insert(id.to_owned(), AnsweredEntry { at: now_ms, refuse: None });
        self.rt.admitted.insert(id.to_owned());
        self.say(now_ms, format!("let {} in", tag(Some(id))));
        vec![RoomEffect::Send(json!({ "t": "admit", "from": me_id, "to": id }))]
    }

    pub fn deny(&mut self, id: &str, now_ms: f64) -> Vec<RoomEffect> {
        let Some(me_id) = self.host_me_id() else { return Vec::new() };
        if !self.rt.answered.contains_key(id) && self.rt.answered.len() >= MAX_PEERS {
            return Vec::new();
        }
        self.rt.answered.insert(id.to_owned(), AnsweredEntry { at: now_ms, refuse: Some(Refusal::Denied) });
        if let Some(key) = self.rt.known.get(id).and_then(|m| m.presence.who.clone()) {
            self.rt.denied_keys.insert(key, now_ms);
        }
        self.say(now_ms, format!("turned {} away", tag(Some(id))));
        self.refresh_members(now_ms);
        vec![RoomEffect::Send(json!({ "t": "refuse", "from": me_id, "to": id, "why": "denied" }))]
    }

    pub fn end_party(&mut self, now_ms: f64) -> Vec<RoomEffect> {
        let Some(me_id) = self.host_me_id() else { return Vec::new() };
        let mut effects = vec![RoomEffect::Send(json!({ "t": "end", "from": me_id }))];
        effects.extend(self.leave_party(now_ms));
        effects
    }

    pub fn handle_message(&mut self, raw: &Value, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        let (Some(msg), Some(me_id), Some(_)) =
            (parse_message(raw), self.self_member.as_ref().map(|m| m.id.clone()), &self.state)
        else {
            return effects;
        };
        let from = msg.from().to_owned();
        if from != me_id {
            if self.is_out(&from)
                || self.rt.left.contains_key(&from)
                || (self.rt.heard.len() >= MAX_PEERS * 2 && !self.rt.heard.contains_key(&from) && !self.in_room(&from))
            {
                return effects;
            }
            self.rt.room_seen = true;
            let was_ghost = self.rt.ghosts.remove(&from);
            if was_ghost {
                self.say(now_ms, format!("{} heard from again", tag(Some(&from))));
            }
            let was_lost = self.is_lost(&from, now_ms) || was_ghost;
            self.rt.heard.insert(from.clone(), now_ms);
            if was_lost {
                self.refresh_members(now_ms);
            }
            self.rt.last_echo_at = Some(now_ms);
        } else {
            self.rt.unanswered = 0;
            self.rt.last_echo_at = Some(now_ms);
        }

        match msg {
            PartyMessage::Ping { from, sent, seq } => {
                if from == me_id {
                    if let Some(rtt) = round_trip(sent, now_ms) {
                        let prev_lag = self.my_lag();
                        push_capped(&mut self.rt.rtts, 8, rtt);
                        let new_lag = self.my_lag();
                        if (new_lag - prev_lag).abs() > 0.02 {
                            if let Some((best_raw, _, sender_lag)) = self.rt.origin_raw {
                                let adjusted = self
                                    .state
                                    .as_mut()
                                    .and_then(|s| s.playback.as_mut())
                                    .filter(|p| !p.timeline.paused && !p.timeline.held)
                                    .is_some_and(|p| {
                                        let desired = now_ms / 1000.0 + best_raw + sender_lag + new_lag;
                                        let delta = desired - p.expected_position(now_ms);
                                        if delta.abs() > 0.12 && delta.abs() <= 5.0 {
                                            p.at_ms -= delta * 1000.0;
                                            true
                                        } else {
                                            false
                                        }
                                    });
                                if adjusted {
                                    self.bump_rev();
                                }
                            }
                        }
                    }
                } else if let Some(s) = seq {
                    self.rt.pinged.insert(from.clone(), s);
                    self.ask_if_stale(&from, now_ms, &mut effects);
                }
            }
            PartyMessage::Presence { from, to } if to == me_id && from != me_id => {
                self.renew(&format!("{} asked", tag(Some(&from))), now_ms, &mut effects);
            }
            PartyMessage::Hello { from } if from != me_id && self.active_me_id().is_some() => {
                if self.is_host() {
                    if since(self.rt.last_reply, now_ms) >= ANSWER_MS {
                        self.rt.last_reply = Some(now_ms);
                        self.send_rules(&mut effects);
                        self.send_timeline(None, now_ms, &mut effects);
                    }
                } else if let Some(st) = &self.state {
                    // One designated backup coalesces simultaneous joins. A host
                    // state cancels its timer before the fallback fires.
                    if st.members.iter().find(|m| !m.lost && !self.is_host_id(m.id())).is_some_and(|m| m.id() == me_id)
                    {
                        self.rt.hello_reply_at.get_or_insert(now_ms + HEAL_MS);
                        // After an explicit handoff a newcomer still identifies
                        // the oldest member as host until it learns rules.host.
                        if st.members.iter().find(|m| !m.lost).is_some_and(|m| m.id() == me_id)
                            && since(self.rt.last_reply, now_ms) >= ANSWER_MS
                        {
                            self.rt.last_reply = Some(now_ms);
                            self.send_rules(&mut effects);
                        }
                    }
                }
            }
            PartyMessage::Bye { from } if from != me_id => {
                let who = self.state_member(&from);
                if self.rt.left.len() >= MAX_PEERS {
                    if let Some(oldest) = self
                        .rt
                        .left
                        .iter()
                        .min_by(|a, b| a.1 .0.total_cmp(&b.1 .0).then_with(|| a.0.cmp(b.0)))
                        .map(|(id, _)| id.clone())
                    {
                        self.rt.left.remove(&oldest);
                    }
                }
                self.rt.left.insert(from.clone(), (now_ms, who.as_ref().map(|m| m.presence.joined_at)));
                self.rt.answered.remove(&from);
                self.rt.admitted.remove(&from);
                self.rt.known.remove(&from);
                self.rt.heard.remove(&from);
                self.rt.pinged.remove(&from);
                self.rt.rejected.remove(&from);
                self.rt.stands_in_for.take_if(|host| *host == from);
                self.rt.listed.retain(|m| m.id() != from);
                self.rt.missing.remove(&from);
                if let Some(w) = who {
                    self.note_left(w, now_ms);
                }
                self.refresh_members(now_ms);
                self.host_duty(now_ms, wall_ms, &mut effects);
            }
            PartyMessage::Rules { from, rules } => self.on_rules(&me_id, from, rules, now_ms, wall_ms, &mut effects),
            PartyMessage::Admit { from, to } => {
                if from != me_id
                    && self.is_host_id(&from)
                    && to != me_id
                    && self.rt.admitted.len() < MAX_PEERS
                    && self.rt.admitted.insert(to.clone())
                {
                    self.refresh_members(now_ms);
                }
                if to == me_id && self.is_host_id(&from) && from != me_id {
                    if self.active_me_id().is_some() {
                        self.renew("the host still has me knocking", now_ms, &mut effects);
                    }
                    self.let_in(now_ms, &mut effects);
                }
            }
            PartyMessage::Refuse { from, to, why }
                if to == me_id
                    && self.state.as_ref().is_some_and(|s| s.knocking)
                    && self.is_host_id(&from)
                    && from != me_id =>
            {
                let msg = match why {
                    Refusal::Locked => "This watch party is locked. Ask the host to unlock it.",
                    Refusal::Denied => "The host didn't let you in.",
                };
                self.fail_join(msg, now_ms, &mut effects);
            }
            PartyMessage::Kick { from, to } if to == me_id && from != me_id && self.is_host_id(&from) => {
                self.exit_with(KICKED, now_ms, &mut effects);
            }
            PartyMessage::End { from } if from != me_id && self.is_host_id(&from) => {
                self.exit_with(ENDED, now_ms, &mut effects);
            }
            PartyMessage::At { from, video_id, position, paused, lag, stalled, length } if self.in_room(&from) => {
                if self
                    .state
                    .as_ref()
                    .and_then(|s| s.playback.as_ref())
                    .is_none_or(|p| p.timeline.media.video_id != video_id)
                {
                    return effects;
                }
                let at_ms = now_ms - (lag + self.my_lag()) * 1000.0;
                let was = self.state.as_ref().and_then(|s| s.positions.get(&from)).and_then(|p| p.stalled);
                if let Some(st) = &mut self.state {
                    st.positions.insert(from, MemberPosition { video_id, position, paused, stalled, length, at_ms });
                }
                self.bump_rev();
                if stalled != was {
                    self.host_duty(now_ms, wall_ms, &mut effects);
                }
            }
            PartyMessage::React { from, emoji } if from != me_id && self.in_room(&from) => {
                self.push_reaction(&from, &emoji, now_ms);
            }
            PartyMessage::Chat { from, id, text } if from != me_id && self.in_room(&from) => {
                self.push_chat(id, &from, text, wall_ms);
            }
            PartyMessage::State { from, tl, no } if from != me_id => {
                self.on_state(&me_id, &from, tl, no, raw, now_ms, wall_ms, &mut effects);
            }
            _ => {}
        }
        effects
    }

    fn on_rules(
        &mut self,
        me_id: &str,
        from: String,
        rules: RoomRules,
        now_ms: f64,
        wall_ms: f64,
        effects: &mut Vec<RoomEffect>,
    ) {
        let Some(st) = &self.state else { return };
        let cur = st.rules.clone();
        // A late joiner may hear cached guest rules before presence identifies
        // the authority. Defer those frames without applying any side effects.
        if st.knocking && st.host_id.is_none() {
            if self.rt.early_rules.len() < MAX_PEERS && self.rt.early_rules.get(&from).is_none_or(|old| rules.v > old.v)
            {
                self.rt.early_rules.insert(from, rules);
            }
            return;
        }
        // A successor may already have transferred the room or changed rules
        // before we receive presence or return from sleep.
        let successor = (st.knocking || self.rt.recovering_until.is_some_and(|until| now_ms <= until))
            && rules.v > cur.v
            && rules.host.as_deref() == Some(&from)
            && st.members.iter().any(|m| m.id() == from && !m.lost && !m.reconnecting && !m.presence.knock);
        if (!self.is_host_id(&from) && !successor)
            || !self.in_room(&from)
            || rules.v < cur.v
            || (rules.v == cur.v && from == self.rt.rules_by)
        {
            return;
        }
        if rules.out.iter().any(|o| o == me_id) {
            self.exit_with(KICKED, now_ms, effects);
            return;
        }
        let removed: Vec<Member> = st
            .members
            .iter()
            .filter(|m| rules.out.iter().any(|o| o == m.id()) && !cur.out.iter().any(|o| o == m.id()))
            .cloned()
            .collect();
        if rules.v > cur.v {
            self.rt.recovering_until = None;
        }
        self.rt.rules_by = from;
        if !rules.locked {
            self.rt.answered.retain(|_, a| a.refuse != Some(Refusal::Locked));
        }
        if let Some(st) = &mut self.state {
            st.rules = rules.clone();
        }
        if self.awaits_host() {
            self.rt.join_timeout_at = None;
        }
        self.bump_rev();
        for m in removed {
            self.push_note(Some(m), "was removed by the host", false, now_ms);
        }
        self.refresh_members(now_ms);
        self.host_duty(now_ms, wall_ms, effects);
    }

    #[allow(clippy::too_many_arguments)]
    fn on_state(
        &mut self,
        me_id: &str,
        from: &str,
        tl: Timeline,
        no: Option<TimelineRef>,
        raw: &Value,
        now_ms: f64,
        wall_ms: f64,
        effects: &mut Vec<RoomEffect>,
    ) {
        if self.is_host_id(from) {
            self.rt.hello_reply_at = None;
        }
        let relay = tl.by != from;
        if relay && !self.rt.presence_seen {
            self.rt.early_relay = Some(raw.clone());
            return;
        }
        let cur = self.state.as_ref().and_then(|s| s.playback.clone());
        let host_id = self.state.as_ref().and_then(|s| s.host_id.clone());
        // The jump limit may leave a refused input ahead of our revision.
        // Do not admit its delayed duplicates once they fall inside the limit.
        if let Some(n) = &no {
            if host_id.as_deref() == Some(from)
                && n.v >= tl.v
                && (self.rt.rejected.contains_key(&n.by) || self.rt.rejected.len() < MAX_PEERS)
            {
                self.rt.rejected.insert(n.by.clone(), n.v);
            }
        }
        let refused = no.as_ref().is_some_and(|n| {
            cur.as_ref()
                .is_some_and(|c| host_id.as_deref() == Some(from) && n.v == c.timeline.v && n.by == c.timeline.by)
        });
        // A faster delivery can improve the origin of a playing revision.
        // Older, reordered replies must never pull the playhead backwards.
        if let Some(c) = cur.as_ref().filter(|c| (c.timeline.v, &c.timeline.by) == (tl.v, &tl.by)) {
            let from_is_host = self.is_host_id(from);
            if from_is_host && tl.held {
                self.rt.hold_heard = now_ms;
                if !c.timeline.held && self.rt.local_release {
                    // The lease ran out, but the hold did not.
                    self.rt.local_release = false;
                    self.install_playback(Playback { at_ms: now_ms, timeline: tl }, now_ms);
                    return;
                }
            }
            if !tl.paused
                && !tl.held
                && !c.timeline.paused
                && !c.timeline.held
                && tl.media.video_id == c.timeline.media.video_id
                && (from_is_host || (!relay && self.in_room(from)))
            {
                let raw = tl.position - now_ms / 1000.0;
                let waking = self.rt.resync_origin && self.rt.recovering_until.is_some_and(|u| now_ms <= u);
                let my_lag = self.my_lag();
                let mut updated_raw = false;
                if let Some((prev_raw, prev_from, prev_lag)) = &mut self.rt.origin_raw {
                    let same_sender = prev_from == from;
                    let delta_raw = raw - *prev_raw;
                    if same_sender {
                        if (delta_raw > 0.0 && delta_raw <= 5.0) || (waking && delta_raw > 0.0) {
                            *prev_raw = raw;
                            updated_raw = true;
                        }
                        if (tl.lag - *prev_lag).abs() > 0.01 {
                            *prev_lag = tl.lag;
                            updated_raw = true;
                        }
                    } else if (raw + tl.lag) - (*prev_raw + *prev_lag) > 0.15
                        && ((raw + tl.lag) - (*prev_raw + *prev_lag) <= 5.0 || waking)
                    {
                        *prev_raw = raw;
                        *prev_from = from.to_owned();
                        *prev_lag = tl.lag;
                        updated_raw = true;
                    }
                    let desired = now_ms / 1000.0 + *prev_raw + *prev_lag + my_lag;
                    let delta = desired - c.expected_position(now_ms);
                    if updated_raw {
                        if (delta.abs() > 0.12 && delta.abs() <= 5.0) || (waking && delta > 0.0) {
                            if let Some(p) = self.state.as_mut().and_then(|s| s.playback.as_mut()) {
                                p.at_ms -= delta * 1000.0;
                            }
                            self.rt.resync_origin = false;
                            self.bump_rev();
                        } else if waking && from_is_host && delta >= -2.0 {
                            self.rt.resync_origin = false;
                        }
                    } else if waking && from_is_host && delta >= -2.0 {
                        self.rt.resync_origin = false;
                    }
                } else {
                    let gain = tl.position + tl.lag + my_lag - c.expected_position(now_ms);
                    if (gain > 0.15 && gain <= 5.0) || (waking && gain > 0.0) {
                        if let Some(p) = self.state.as_mut().and_then(|s| s.playback.as_mut()) {
                            p.at_ms -= gain * 1000.0;
                        }
                        self.rt.origin_raw = Some((raw, from.to_owned(), tl.lag));
                        self.rt.resync_origin = false;
                        self.bump_rev();
                    } else if waking && from_is_host && gain >= -2.0 {
                        self.rt.resync_origin = false;
                    }
                }
            }
            return;
        }
        let member_ids: Option<Vec<String>> = self
            .rt
            .presence_seen
            .then(|| self.state.as_ref().map(|s| s.members.iter().map(|m| m.id().to_owned()).collect()))
            .flatten();
        let cur_ref = cur.as_ref().map(|c| TimelineRef { v: c.timeline.v, by: c.timeline.by.clone() });
        let host_only = self.state.as_ref().is_some_and(|s| s.rules.control == RoomControl::Host);
        let is_rejected = self.rt.rejected.get(&tl.by).copied() == Some(tl.v);
        let takes = refused
            || (!is_rejected
                && if relay {
                    self.relay_takes(from, cur.as_ref(), &tl)
                } else {
                    takes_over(cur_ref.as_ref(), &tl, member_ids.as_deref(), host_id.as_deref(), host_only)
                });
        if !takes {
            let ahead =
                cur.as_ref().is_some_and(|c| c.timeline.v > tl.v || (c.timeline.v == tl.v && c.timeline.by > tl.by));
            if since(self.rt.last_answer, now_ms) >= ANSWER_MS {
                if ahead
                    && self.active_me_id().is_some()
                    && (self.is_host() || self.is_host_id(from) || cur.as_ref().is_some_and(|p| p.timeline.by == me_id))
                {
                    self.rt.last_answer = Some(now_ms);
                    if host_only && self.is_host() && !relay {
                        self.send_rules(effects);
                    }
                    self.send_timeline(None, now_ms, effects);
                } else if let Some(mut accepted) = cur.filter(|_| !ahead && self.is_host() && !relay) {
                    self.rt.last_answer = Some(now_ms);
                    if host_only {
                        self.send_rules(effects);
                    }
                    let refused_ref = TimelineRef { v: tl.v, by: tl.by };
                    if tl.v <= accepted.timeline.v + V_JUMP_MAX {
                        // A third peer may have accepted the refused edit and miss
                        // this packet. Advance past tl.v so repairs converge cleanly
                        // and never reuse the refused (v, by).
                        accepted.timeline.v = tl.v + 1;
                        accepted.timeline.by = me_id.to_owned();
                        if self.rt.rejected.get(&refused_ref.by).is_some_and(|&rv| rv <= accepted.timeline.v) {
                            self.rt.rejected.remove(&refused_ref.by);
                        }
                        self.install_playback(accepted, now_ms);
                    } else {
                        // A huge jump (> V_JUMP_MAX) cannot be accepted by any honest peer.
                        // Keep authoritative v below the jump window, remember it so delayed
                        // duplicates cannot enter once v catches up, and repeat the refusal
                        // on the repair timer in case this packet is lost.
                        if self.rt.rejected.contains_key(&refused_ref.by) || self.rt.rejected.len() < MAX_PEERS {
                            self.rt.rejected.insert(refused_ref.by.clone(), refused_ref.v);
                        }
                        self.rt.repair_at = Some(now_ms + 600.0);
                        self.rt.repair_remaining = 2;
                        self.rt.repair_no = Some(refused_ref.clone());
                    }
                    self.send_timeline(Some(refused_ref), now_ms, effects);
                }
            }
            return;
        }
        // Before the first self ping returns, a prompt Hello reply gives a
        // conservative provisional estimate for a previously unknown timeline.
        let hello_rtt = since(self.rt.last_hello, now_ms);
        let lag = if cur.is_none()
            && self.rt.rtts.is_empty()
            && (0.0..=crate::messages::LAG_MAX * 2000.0).contains(&hello_rtt)
        {
            (hello_rtt / 2000.0 * 0.85).clamp(tl.lag, crate::messages::LAG_MAX)
        } else {
            tl.lag + self.my_lag()
        };
        let next = Playback { at_ms: now_ms - lag * 1000.0, timeline: tl.clone() };
        if let Some(c) = cur.as_ref().filter(|c| tl.v != c.timeline.v || tl.by != c.timeline.by) {
            self.describe_change(c, &next, now_ms);
            if c.timeline.media.video_id != tl.media.video_id {
                self.reset_media(now_ms);
            }
        }
        let origin_raw = (!tl.paused && !tl.held).then(|| (tl.position - now_ms / 1000.0, from.to_owned(), tl.lag));
        self.install_playback(next, now_ms);
        self.rt.origin_raw = origin_raw;
        self.check_joined(effects);
        self.host_duty(now_ms, wall_ms, effects);
    }

    pub fn handle_presence(&mut self, list: Vec<PartyPresence>, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        let (Some(me_id), Some(_)) = (self.self_member.as_ref().map(|m| m.id.clone()), &self.state) else {
            return effects;
        };
        // Retire a Bye tombstone once presence confirms the departure. A new
        // knock or a fresh listing can then reuse the same id.
        self.rt.left.retain(|id, (at, joined)| {
            now_ms - *at < LIVE_MS && list.iter().any(|m| &m.id == id && !m.knock && *joined == Some(m.joined_at))
        });
        let mut filtered: Vec<Member> = list
            .into_iter()
            .filter(|m| !self.rt.left.contains_key(&m.id))
            .take(MAX_PEERS)
            .map(Member::from_presence)
            .collect();
        let mut rejoined = Vec::new();
        for m in &mut filtered {
            if let Some(old) = self.rt.known.get(m.id()) {
                if old.presence.revision_cmp(&m.presence).is_gt() {
                    *m = old.clone();
                } else if m.presence.joined_at > old.presence.joined_at {
                    self.rt.pinged.remove(m.id());
                    self.rt.asked.remove(m.id());
                    self.rt.waiting_since.remove(m.id());
                    self.rt.stall_since.remove(m.id());
                    self.rt.rejected.remove(m.id());
                    rejoined.push(m.id().to_owned());
                    if m.presence.knock && !old.presence.knock {
                        self.rt.admitted.remove(m.id());
                        self.rt.answered.remove(m.id());
                    }
                }
            }
            if self.rt.known.get(m.id()).is_none_or(|old| old.presence != m.presence) {
                self.rt.presence_at.insert(m.id().to_owned(), now_ms);
                self.rt.heard.insert(m.id().to_owned(), now_ms);
                self.rt.ghosts.remove(m.id());
            }
        }
        if !rejoined.is_empty() {
            let mut cleared = false;
            if let Some(st) = &mut self.state {
                for id in &rejoined {
                    cleared |= st.positions.remove(id).is_some();
                }
            }
            if cleared {
                self.bump_rev();
            }
        }
        if filtered.iter().any(|m| m.id() != me_id) {
            self.rt.room_seen = true;
        }
        if std::mem::take(&mut self.rt.place_in_line) {
            let last =
                filtered.iter().filter(|m| m.id() != me_id).map(|m| m.presence.joined_at).fold(0.0_f64, f64::max);
            if let Some(me) = self.self_member.as_mut().filter(|me| me.joined_at <= last) {
                me.joined_at = last + 1.0;
                me.seq += 1;
                self.schedule_entry(SETTLE_MS, now_ms);
            }
        }
        for m in &filtered {
            self.rt.known.insert(m.id().to_owned(), m.clone());
            if m.id() != me_id {
                self.rt.heard.entry(m.id().to_owned()).or_insert(now_ms);
            }
        }
        let after: HashSet<String> = filtered.iter().map(|m| m.id().to_owned()).collect();
        if self.rt.presence_seen {
            let before_in: HashSet<String> =
                self.rt.listed.iter().filter(|m| !m.presence.knock).map(|m| m.id().to_owned()).collect();
            let quiet = self.state.as_ref().is_some_and(|s| s.quiet);
            if !quiet {
                for m in &filtered {
                    if !m.presence.knock
                        && !before_in.contains(m.id())
                        && !self.rt.missing.contains_key(m.id())
                        && m.id() != me_id
                        && !self.is_out(m.id())
                    {
                        self.push_note(Some(m.clone()), "joined", false, now_ms);
                    }
                }
            }
            for m in &self.rt.listed {
                if !after.contains(m.id()) && !m.presence.knock && m.id() != me_id && self.rt.missing.len() < MAX_PEERS
                {
                    self.rt
                        .missing
                        .entry(m.id().to_owned())
                        .or_insert(MissingEntry { member: m.clone(), since: now_ms });
                }
            }
        }
        for id in &after {
            self.rt.missing.remove(id);
        }
        self.rt.presence_seen = true;
        self.rt.listed = filtered;
        self.prune_peers(now_ms);
        self.refresh_members(now_ms);
        if let Some(host) = self.state.as_ref().and_then(|s| s.host_id.as_deref()) {
            let best = self
                .rt
                .early_rules
                .iter()
                .filter(|(from, rules)| {
                    from.as_str() == host
                        || (rules.host.as_ref() == Some(from)
                            && self.state_member(from).is_some_and(|m| !m.lost && !m.reconnecting && !m.presence.knock))
                })
                .max_by_key(|(from, rules)| (rules.v, from.as_str() == host, *from))
                .map(|(from, _)| from.clone());
            if let Some(from) = best {
                let rules = self.rt.early_rules.remove(&from).unwrap();
                self.on_rules(&me_id, from, rules, now_ms, wall_ms, &mut effects);
            }
            if !self.pending_join {
                self.rt.early_rules.clear();
            }
        }
        if let Some(raw) = self.rt.early_relay.take() {
            effects.extend(self.handle_message(&raw, now_ms, wall_ms));
        }
        self.host_duty(now_ms, wall_ms, &mut effects);
        self.flush_pending_entry(now_ms, &mut effects);
        effects
    }

    fn prune_peers(&mut self, now_ms: f64) {
        let rt = &mut self.rt;
        let active: HashSet<_> =
            rt.listed.iter().map(Member::id).chain(rt.missing.keys().map(String::as_str)).collect();
        rt.left.retain(|_, (at, _)| now_ms - *at < LIVE_MS);
        rt.heard.retain(|id, at| active.contains(id.as_str()) || now_ms - *at < LIVE_MS);
        if rt.heard.len() > MAX_PEERS * 2 {
            rt.heard.retain(|id, _| active.contains(id.as_str()));
        }
        rt.known.retain(|id, _| rt.heard.contains_key(id) || active.contains(id.as_str()));
        rt.presence_at.retain(|id, _| rt.known.contains_key(id));
        rt.ghosts.retain(|id| active.contains(id.as_str()));
        rt.pinged.retain(|id, _| rt.heard.contains_key(id));
        rt.asked.retain(|id, _| rt.heard.contains_key(id));
        rt.answered.retain(|id, _| rt.known.contains_key(id));
        rt.admitted.retain(|id| rt.known.contains_key(id));
        rt.stall_holds.retain(|id, _| rt.known.contains_key(id));
        rt.rejected.retain(|id, _| rt.known.contains_key(id));
        rt.awaited.retain(|id| rt.known.contains_key(id));
        rt.denied_keys.retain(|_, at| now_ms - *at < DENIED_MS);
    }

    /// Advances periodic timers (ping, heartbeat, duty, entry settle, join timeout, expirations).
    pub fn tick(&mut self, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        if self.state.is_none() || self.self_member.is_none() || !now_ms.is_finite() {
            return effects;
        }
        let last_wall = self.rt.last_tick_wall.replace(wall_ms);
        if let Some(last) = self.rt.last_tick_now.replace(now_ms) {
            let dt = (now_ms - last).max(0.0);
            // Some monotonic clocks stop while the device sleeps.
            let slept = last_wall.is_some_and(|last| wall_ms - last - dt > 5_000.0);
            if dt > 15_000.0 || slept {
                self.rt.recovering_until = Some(now_ms + GHOST_MS);
                self.rt.resync_origin = true;
                for heard in self.rt.heard.values_mut() {
                    *heard = now_ms;
                }
                if let Some(at) = &mut self.rt.join_timeout_at {
                    *at += dt;
                    self.rt.join_started += dt;
                }
                self.rt.unanswered = 0;
                self.rt.next_ping_at = Some(now_ms);
                // Retry wake Hello promptly if the initial Hello/reply drops on a lossy link.
                self.rt.next_duty_at = Some(now_ms + 1_000.0);
                // Give a waking former host time to learn about a successor before emitting heartbeats.
                self.rt.next_heartbeat_at = Some(now_ms + HEAL_MS);
                self.rt.stale_since = None;
                self.rt.rtts.clear();
                self.refresh_members(now_ms);
                if self.is_live() {
                    self.send_hello(now_ms, &mut effects);
                }
            }
        }
        // Expire transient notes and reactions.
        let mut expired_ui = false;
        if let Some(st) = &mut self.state {
            let notes_before = st.notes.len();
            let reactions_before = st.reactions.len();
            st.notes.retain(|n| now_ms < n.expires_at);
            st.reactions.retain(|r| now_ms < r.expires_at);
            expired_ui = st.notes.len() != notes_before || st.reactions.len() != reactions_before;
        }
        if expired_ui {
            self.bump_rev();
        }
        self.flush_pending_entry(now_ms, &mut effects);
        if self.rt.join_timeout_at.is_some_and(|at| now_ms >= at) {
            self.rt.join_timeout_at = None;
            self.join_timed_out(now_ms, &mut effects);
            if self.state.is_none() {
                return effects;
            }
        }
        // A disconnected guest or silent host drop can leave a hold unreleased.
        // A hold is a temporary lease, never a permanent pause.
        self.expire_hold(now_ms, &mut effects);
        if !self.is_live() {
            if self.rt.reconnect_at.is_some_and(|at| now_ms >= at) {
                self.rt.reconnect_at = None;
                effects.push(RoomEffect::Reconnect);
            }
            return effects;
        }
        if since(self.rt.live_since, now_ms) >= 30_000.0 {
            self.rt.reconnect_attempt = 0;
        }
        if self.rt.hello_reply_at.is_some_and(|at| now_ms >= at) {
            self.rt.hello_reply_at = None;
            self.send_rules(&mut effects);
            self.send_timeline(None, now_ms, &mut effects);
        }
        let steady = self.rt.rtts.len() >= 3 && self.rt.missing.is_empty() && self.rt.stale_since.is_none();
        if advance_timer(&mut self.rt.next_ping_at, now_ms, if steady { STEADY_PING_MS } else { PING_MS }) {
            self.send_ping(now_ms, &mut effects);
            if !self.is_live() {
                return effects;
            }
        }
        // Repeat the latest edit after a burst. A dropped seek should
        // not leave a peer on the old episode until a 30s paused heartbeat.
        if self.rt.repair_at.is_some_and(|t| t <= now_ms) {
            self.rt.repair_remaining = self.rt.repair_remaining.saturating_sub(1);
            self.rt.repair_at = (self.rt.repair_remaining > 0)
                .then_some(now_ms + if self.rt.repair_remaining == 2 { 1400.0 } else { 2400.0 });
            let repair_no =
                if self.rt.repair_remaining > 0 { self.rt.repair_no.clone() } else { self.rt.repair_no.take() };
            if self.is_host()
                || self.state.as_ref().is_some_and(|s| {
                    !s.knocking
                        && s.rules.control == RoomControl::Everyone
                        && s.playback.as_ref().is_some_and(|p| p.timeline.by == s.me)
                })
            {
                self.send_timeline(repair_no, now_ms, &mut effects);
            }
        }
        let paused_v =
            self.state.as_ref().and_then(|s| s.playback.as_ref()).filter(|p| p.timeline.paused).map(|p| p.timeline.v);
        let is_held = self.state.as_ref().and_then(|s| s.playback.as_ref()).is_some_and(|p| p.timeline.held);
        let hb_step = if is_held {
            HOLD_HEARTBEAT_MS
        } else if paused_v.is_some() && paused_v == self.rt.paused_hb_sent_v {
            PAUSED_HEARTBEAT_MS
        } else {
            HEARTBEAT_MS
        };
        if advance_timer(&mut self.rt.next_heartbeat_at, now_ms, hb_step) && self.is_host() {
            let rules_v = self.state.as_ref().map_or(0, |s| s.rules.v);
            if rules_v > 0
                && (rules_v != self.rt.last_rules_sent_v
                    || self.rt.next_rules_heartbeat_at.is_none_or(|at| now_ms >= at))
            {
                self.rt.last_rules_sent_v = rules_v;
                self.rt.next_rules_heartbeat_at = Some(now_ms + RULES_HEARTBEAT_MS);
                self.send_rules(&mut effects);
            }
            self.send_timeline(None, now_ms, &mut effects);
            self.rt.paused_hb_sent_v = paused_v;
        }
        if advance_timer(&mut self.rt.next_duty_at, now_ms, DUTY_MS) {
            self.duty(now_ms, wall_ms, &mut effects);
        } else if self.rt.loading_budget.due(now_ms) || self.rt.stall_budget.due(now_ms) {
            self.host_duty(now_ms, wall_ms, &mut effects);
        }
        effects
    }

    fn schedule_entry(&mut self, wait_ms: f64, now_ms: f64) {
        if self.rt.pending_entry_at.is_some() {
            return;
        }
        self.rt.entry_sent.retain(|t| now_ms - *t < PRESENCE_WINDOW_MS);
        let free = if self.rt.entry_sent.len() < PRESENCE_MAX {
            now_ms
        } else {
            self.rt.entry_sent[self.rt.entry_sent.len() - PRESENCE_MAX] + PRESENCE_WINDOW_MS
        };
        self.rt.pending_entry_at = Some((now_ms + wait_ms).max(free));
    }

    fn flush_pending_entry(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if !self.rt.pending_entry_at.is_some_and(|at| now_ms >= at) {
            return;
        }
        self.rt.pending_entry_at = None;
        if !self.is_live() {
            return;
        }
        let Some(me) = self.self_member.clone() else { return };
        push_capped(&mut self.rt.entry_sent, PRESENCE_MAX, now_ms);
        if self.rt.stale_since.is_some() {
            self.rt.unconfirmed += 1;
            self.rt.stale_since = Some(now_ms);
        }
        self.rt.sent_seq = me.seq;
        effects.push(RoomEffect::Track(me));
    }

    fn reopen(&mut self, why: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if self.rt.reconnect_at.is_some() || self.state.as_ref().is_some_and(|s| s.error.is_some()) {
            return;
        }
        self.say(now_ms, why);
        self.rt.disconnected_since.get_or_insert(now_ms);
        self.rt.unanswered = 0;
        let mut changed = false;
        if let Some(st) = &mut self.state {
            if st.status != PartyStatus::Error {
                st.status = PartyStatus::Error;
                changed = true;
            }
        }
        if changed {
            self.bump_rev();
        }
        // First failure reconnects immediately. Repeated failures are coalesced
        // until a deterministic per-peer deadline, with a bounded delay.
        let attempt = self.rt.reconnect_attempt;
        self.rt.reconnect_attempt = attempt.saturating_add(1);
        if attempt == 0 {
            effects.push(RoomEffect::Reconnect);
        } else if let Some(me) = &self.self_member {
            let jitter = me.id.bytes().fold(attempt, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b))) % 500;
            self.rt.reconnect_at = Some(now_ms + 500.0 * f64::from(1 << attempt.min(5)) + f64::from(jitter));
        }
    }

    fn join_timed_out(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if self.state.as_ref().is_some_and(|s| !s.knocking && s.playback.is_some()) || self.awaits_host() {
            return;
        }
        if self.rt.room_seen && now_ms - self.rt.join_started < JOIN_GIVE_UP_MS {
            self.rt.join_timeout_at = Some((now_ms + JOIN_TIMEOUT_MS).min(self.rt.join_started + JOIN_GIVE_UP_MS));
            if self.is_live() {
                self.send_hello(now_ms, effects);
                self.renew("waiting for admission", now_ms, effects);
            }
            return;
        }
        let msg =
            if self.rt.room_seen || !self.is_live() { UNREACHABLE } else { "There's no watch party with that code." };
        self.fail_join(msg, now_ms, effects);
    }

    fn fail_join(&mut self, msg: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if !std::mem::take(&mut self.pending_join) {
            return;
        }
        self.say(now_ms, format!("join failed: {msg}"));
        self.exit_with(msg, now_ms, effects);
        effects.push(RoomEffect::JoinFailed(msg.to_owned()));
    }

    fn check_joined(&mut self, effects: &mut Vec<RoomEffect>) {
        if self.pending_join && self.state.as_ref().is_some_and(|s| !s.knocking && s.playback.is_some()) {
            self.pending_join = false;
            self.rt.early_rules.clear();
            self.rt.join_timeout_at = None;
            effects.push(RoomEffect::Joined);
        }
    }

    fn let_in(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if self.state.as_ref().is_none_or(|s| !s.knocking) {
            return;
        }
        self.rt.join_timeout_at = Some(now_ms + JOIN_TIMEOUT_MS);
        self.say(now_ms, "let in");
        if let Some(st) = &mut self.state {
            st.knocking = false;
        }
        self.bump_rev();
        if let Some(m) = &mut self.self_member {
            m.knock = false;
            m.seq += 1;
        }
        self.rt.pending_entry_at = Some(now_ms);
        self.flush_pending_entry(now_ms, effects);
        self.refresh_members(now_ms);
        self.check_joined(effects);
    }

    fn send_hello(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else { return };
        self.rt.last_hello = Some(now_ms);
        effects.push(RoomEffect::Send(json!({ "t": "hello", "from": me_id })));
    }

    fn send_ping(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else { return };
        if self.is_live() && self.rt.unanswered >= ECHO_MISSES {
            let n = self.rt.unanswered;
            self.reopen(&format!("my last {n} pings haven't come back: reconnecting"), now_ms, effects);
            return;
        }
        effects.push(RoomEffect::Send(json!({ "t": "ping", "from": me_id, "sent": now_ms, "seq": self.rt.sent_seq })));
        self.rt.unanswered += 1;
    }

    fn send_rules(&self, effects: &mut Vec<RoomEffect>) {
        if let (Some(st), Some(me)) = (&self.state, &self.self_member) {
            if st.rules.v > 0 {
                effects.push(RoomEffect::Send(json!({ "t": "rules", "from": me.id, "rules": st.rules })));
            }
        }
    }

    fn send_timeline(&self, no: Option<TimelineRef>, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else { return };
        let Some(p) = &st.playback else { return };
        let mut tl = p.timeline.clone();
        tl.position = p.expected_position(now_ms);
        tl.lag = self.my_lag();
        let mut obj = json!({ "t": "state", "from": me.id, "tl": tl });
        if let Some(n) = no {
            obj["no"] = json!(n);
        }
        effects.push(RoomEffect::Send(obj));
    }

    fn renew(&mut self, why: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if self.self_member.is_none() || since(self.rt.last_renew, now_ms) < HEAL_MS {
            return;
        }
        self.rt.last_renew = Some(now_ms);
        self.say(now_ms, format!("sending my entry again: {why}"));
        self.schedule_entry(0.0, now_ms);
        self.flush_pending_entry(now_ms, effects);
    }

    fn ask_for_entry(&mut self, id: &str, why: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else { return };
        if since(self.rt.asked.get(id).copied(), now_ms) < HEAL_MS {
            return;
        }
        self.rt.asked.insert(id.to_owned(), now_ms);
        self.say(now_ms, format!("asked {} for its entry: {why}", tag(Some(id))));
        effects.push(RoomEffect::Send(json!({ "t": "presence", "from": me_id, "to": id })));
    }

    fn ask_if_stale(&mut self, id: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let theirs = self.rt.pinged.get(id).copied().unwrap_or(0);
        if let Some(es) = self.rt.listed.iter().find(|m| m.id() == id).map(|m| m.presence.seq).filter(|&es| es < theirs)
        {
            self.ask_for_entry(id, &format!("stale #{es} < #{theirs}"), now_ms, effects);
        }
    }

    fn is_lost(&self, id: &str, now_ms: f64) -> bool {
        let quiet = since(self.rt.heard.get(id).copied(), now_ms);
        quiet >= if self.rt.missing.contains_key(id) { LIVE_MS } else { GHOST_MS }
    }

    fn relay_takes(&self, from: &str, cur: Option<&Playback>, tl: &Timeline) -> bool {
        let Some(st) = &self.state else { return false };
        if !self.in_room(from) {
            return false;
        }
        let host = st.host_id.as_deref() == Some(from);
        if !host {
            if st.rules.control != RoomControl::Everyone {
                return false;
            }
            let author_gone = !self.in_room(&tl.by);
            let missing_author_oldest_relay = self.rt.missing.contains_key(&tl.by)
                && st
                    .members
                    .iter()
                    .find(|m| !m.lost && !m.reconnecting && m.id() != st.me)
                    .is_some_and(|m| m.id() == from);
            if !author_gone && !missing_author_oldest_relay {
                return false;
            }
        }
        let Some(c) = cur else { return true };
        if tl.v < c.timeline.v || (tl.v == c.timeline.v && tl.by <= c.timeline.by) {
            return false;
        }
        host || tl.v - c.timeline.v <= V_JUMP_MAX
    }

    fn talking_unlisted(&self, now_ms: f64) -> Vec<String> {
        let Some(me) = &self.self_member else { return Vec::new() };
        self.rt
            .heard
            .iter()
            .filter(|(id, &at)| {
                now_ms - at < LIVE_MS
                    && id.as_str() != me.id
                    && !self.rt.missing.contains_key(*id)
                    && !self.rt.listed.iter().any(|m| m.id() == id.as_str())
                    && !self.is_out(id)
                    && self.rt.known.get(*id).is_some_and(|k| !k.presence.knock || self.rt.admitted.contains(*id))
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn refresh_members(&mut self, now_ms: f64) {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else { return };
        let up_to_date = self.rt.listed.iter().find(|m| m.id() == me.id).is_some_and(|m| m.presence.seq >= me.seq);
        if !self.rt.presence_seen || up_to_date {
            self.rt.stale_since = None;
        } else {
            self.rt.stale_since.get_or_insert(now_ms);
        }
        if self.rt.presence_seen && up_to_date {
            self.rt.unconfirmed = 0;
        }
        let mut others: Vec<Member> = self
            .rt
            .listed
            .iter()
            .filter(|m| {
                m.id() != me.id
                    && !self.rt.missing.contains_key(m.id())
                    && !self.rt.ghosts.contains(m.id())
                    && !self.is_out(m.id())
            })
            .cloned()
            .map(|mut m| {
                if m.presence.knock && self.rt.admitted.contains(m.id()) {
                    m.presence.knock = false;
                }
                m.lost = self.is_lost(m.id(), now_ms);
                m
            })
            .collect();
        let knockers: Vec<Member> = others
            .iter()
            .filter(|m| {
                m.presence.knock
                    && (st.rules.approve || self.was_removed(&m.presence))
                    && self.rt.answered.get(m.id()).and_then(|a| a.refuse).is_none()
            })
            .cloned()
            .collect();
        others.retain(|m| !m.presence.knock);

        let lost = self.rt.missing.values().filter(|x| !self.is_out(x.member.id())).map(|x| {
            let mut m = x.member.clone();
            m.lost = self.is_lost(m.id(), now_ms);
            m.reconnecting = !m.lost;
            m
        });
        let unlisted = self.talking_unlisted(now_ms).into_iter().filter_map(|id| {
            let mut m = self.rt.known.get(&id)?.clone();
            m.presence.knock = false;
            m.reconnecting = true;
            m.lost = false;
            Some(m)
        });

        let mut members = others;
        members.extend(lost);
        members.extend(unlisted);
        members.push(Member::from_presence(me.clone()));
        members.sort_by(|a, b| a.presence.joined_at.total_cmp(&b.presence.joined_at).then_with(|| a.id().cmp(b.id())));

        let present: Vec<&Member> = members.iter().filter(|m| !m.lost && !m.presence.knock).collect();
        let named = st.rules.host.as_deref().and_then(|h| present.iter().find(|m| m.id() == h).copied());
        let host_id = named.or_else(|| present.first().copied()).map(|m| m.id().to_owned());
        let before = st.host_id.clone();
        let me_id = me.id.clone();
        let has_to_ask = st.rules.approve || self.was_removed(me);

        let mut changed = false;
        if let Some(st) = &mut self.state {
            if st.knocking && has_to_ask && before != host_id && before.is_some() {
                // A waiting guest cannot approve itself after the last host leaves.
                // Ask the successor for rules or leave with a bounded timeout.
                self.rt.join_timeout_at = Some(now_ms + JOIN_TIMEOUT_MS);
                self.rt.last_hello = None;
            }
            let old_len = st.positions.len();
            st.positions.retain(|id, _| members.iter().any(|m| m.id() == id));
            changed |= old_len != st.positions.len();
            if st.members != members || st.knockers != knockers || st.host_id != host_id {
                st.members = members.clone();
                st.knockers = knockers;
                st.host_id = host_id.clone();
                changed = true;
            }
        }
        if before.as_deref() == Some(me_id.as_str()) && host_id.as_deref() != Some(me_id.as_str()) {
            if let Some((start, _)) = self.rt.loading_budget.active.take() {
                self.rt.held_at.get_or_insert((start, true));
            }
            if let Some((start, _)) = self.rt.stall_budget.active.take() {
                self.rt.held_at.get_or_insert((start, false));
            }
        }
        if changed {
            self.bump_rev();
        }
        if self.rt.presence_seen && before.is_some() && host_id.is_some() && before != host_id {
            let who = host_id.as_deref().and_then(|h| members.iter().find(|m| m.id() == h).cloned());
            self.push_note(who, "is now the host", false, now_ms);
        }
    }

    fn duty(&mut self, now_ms: f64, wall_ms: f64, effects: &mut Vec<RoomEffect>) {
        let (Some(st), Some(me_id)) = (&self.state, self.self_member.as_ref().map(|m| m.id.clone())) else { return };
        let live = st.status == PartyStatus::Live;
        let hello_gap = if self.rt.resync_origin && self.rt.recovering_until.is_some_and(|u| now_ms <= u) {
            1_000.0
        } else {
            HEAL_MS
        };
        if (st.playback.is_none()
            || st.knocking && st.rules.v == 0
            || self.rt.resync_origin && self.rt.recovering_until.is_some_and(|u| now_ms <= u))
            && live
            && since(self.rt.last_hello, now_ms) >= hello_gap
        {
            self.send_hello(now_ms, effects);
        }
        if self.rt.stale_since.is_some_and(|s| now_ms - s >= HEAL_MS) && self.rt.pending_entry_at.is_none() && live {
            self.rt.stale_since = Some(now_ms);
            if self.rt.unconfirmed >= 3 {
                self.reopen("presence entry stayed stale: reconnecting", now_ms, effects);
            } else {
                self.schedule_entry(0.0, now_ms);
                self.flush_pending_entry(now_ms, effects);
            }
        }

        let mut gone = false;
        if !self.rt.missing.is_empty() {
            let mut missing_ids: Vec<String> = self.rt.missing.keys().cloned().collect();
            missing_ids.sort_unstable();
            for id in missing_ids {
                let deadline = self.rt.missing[&id]
                    .since
                    .max(self.rt.heard.get(&id).copied().unwrap_or(f64::NEG_INFINITY) + LIVE_MS);
                if self.is_lost(&id, now_ms) && now_ms - deadline >= GONE_MS {
                    if let Some(entry) = self.rt.missing.remove(&id) {
                        self.rt.heard.remove(&id);
                        if !self.is_out(&id) {
                            self.note_left(entry.member, now_ms);
                        }
                        gone = true;
                    }
                }
            }
        }
        if self.is_live() && !self.rt.listed.is_empty() {
            let newly_ghosted: Vec<Member> = self
                .rt
                .listed
                .iter()
                .filter(|m| {
                    m.id() != me_id
                        && !self.rt.missing.contains_key(m.id())
                        && !self.rt.ghosts.contains(m.id())
                        && now_ms - self.rt.heard.get(m.id()).copied().unwrap_or(now_ms) >= GHOST_MS + GONE_MS
                })
                .cloned()
                .collect();
            for m in newly_ghosted {
                self.rt.ghosts.insert(m.id().to_owned());
                if !m.presence.knock && !self.is_out(m.id()) {
                    self.note_left(m, now_ms);
                }
                gone = true;
            }
        }
        if !self.rt.pinged.is_empty() {
            let mut pinged = self.rt.pinged.keys().cloned().collect::<Vec<_>>();
            pinged.sort_unstable();
            for id in pinged {
                self.ask_if_stale(&id, now_ms, effects);
            }
        }
        if !self.rt.heard.is_empty() {
            let mut need_ask: Vec<String> = self
                .rt
                .heard
                .iter()
                .filter(|(id, at)| {
                    now_ms - **at < LIVE_MS
                        && id.as_str() != me_id
                        && !self.is_out(id)
                        && (!self.rt.listed.iter().any(|m| m.id() == id.as_str())
                            || self.rt.missing.contains_key(id.as_str()))
                })
                .map(|(id, _)| id.clone())
                .collect();
            need_ask.sort_unstable();
            for id in need_ask {
                self.ask_for_entry(&id, "talking, missing from presence", now_ms, effects);
            }
        }

        let changed = self.state.as_ref().is_some_and(|st| {
            let shown_lost: HashSet<&str> = st.members.iter().filter(|m| m.lost).map(Member::id).collect();
            let now_lost: HashSet<&str> =
                st.members.iter().filter(|m| m.id() != me_id && self.is_lost(m.id(), now_ms)).map(Member::id).collect();
            if shown_lost != now_lost {
                return true;
            }
            let shown_unlisted: HashSet<String> = st
                .members
                .iter()
                .filter(|m| m.reconnecting && !self.rt.missing.contains_key(m.id()))
                .map(|m| m.id().to_owned())
                .collect();
            let cur_unlisted: HashSet<String> = self.talking_unlisted(now_ms).into_iter().collect();
            shown_unlisted != cur_unlisted
        });
        if gone || changed {
            self.refresh_members(now_ms);
        }
        self.prune_peers(now_ms);
        self.give_back(now_ms, wall_ms, effects);
        self.host_duty(now_ms, wall_ms, effects);
    }

    /// Whoever only stood in for a host without a line is not the host any more once that one is back.
    fn give_back(&mut self, now_ms: f64, wall_ms: f64, effects: &mut Vec<RoomEffect>) {
        let is_back = |m: &Member| !m.lost && !m.reconnecting && !m.presence.knock;
        let host = self.rt.stands_in_for.clone().filter(|id| self.state_member(id).is_some_and(|m| is_back(&m)));
        let Some(host) = host.filter(|_| self.is_host()) else {
            self.rt.returned_at = None;
            return;
        };
        if now_ms - *self.rt.returned_at.get_or_insert(now_ms) >= RETURN_MS {
            (self.rt.stands_in_for, self.rt.returned_at) = (None, None);
            effects.extend(self.apply_rules(
                RulesPatch { host: Some(Some(host)), ..Default::default() },
                now_ms,
                wall_ms,
            ));
        }
    }

    fn host_duty(&mut self, now_ms: f64, wall_ms: f64, effects: &mut Vec<RoomEffect>) {
        let Some(me_id) = self.host_me_id() else { return };
        let Some(st) = &self.state else { return };
        let Some(p) = st.playback.clone() else { return };
        if st.rules.host.as_deref().is_some_and(|host| host != me_id)
            || (st.rules.host.is_none() && self.rt.rules_by != me_id)
        {
            self.rt.stands_in_for = st
                .rules
                .host
                .clone()
                .filter(|host| *host != me_id && !self.rt.left.contains_key(host) && !self.is_out(host));
            effects.extend(self.apply_rules(
                RulesPatch { host: Some(Some(me_id)), ..Default::default() },
                now_ms,
                wall_ms,
            ));
            return;
        }
        if st.rules.v == 0 {
            effects.extend(self.apply_rules(RulesPatch::default(), now_ms, wall_ms));
            return;
        }

        let goes_on = self.rt.goes_on_until.is_some_and(|until| now_ms < until);
        let (locked, approve, wait_rule, stall_rule) = (
            st.rules.locked,
            st.rules.approve,
            st.rules.wait && !p.timeline.paused && !self.rt.starts_anyway,
            st.rules.stall && !p.timeline.paused && !goes_on,
        );
        let members = st.members.clone();
        let knocking: Vec<(String, bool, bool)> = self
            .rt
            .listed
            .iter()
            .filter(|m| m.presence.knock && !self.is_out(m.id()))
            .map(|m| {
                let is_denied = m.presence.who.as_ref().is_some_and(|who| self.rt.denied_keys.contains_key(who));
                (m.id().to_owned(), approve || self.was_removed(&m.presence), is_denied)
            })
            .collect();
        for (id, has_to_ask, is_denied) in knocking {
            let prev = self.rt.answered.get(&id);
            if prev.is_some_and(|a| now_ms - a.at < DUTY_MS) {
                continue;
            }
            let denied = match prev {
                Some(answer) => answer.refuse == Some(Refusal::Denied),
                None => is_denied,
            };
            if denied || locked {
                let why = if denied { Refusal::Denied } else { Refusal::Locked };
                self.rt.answered.insert(id.clone(), AnsweredEntry { at: now_ms, refuse: Some(why) });
                effects.push(RoomEffect::Send(json!({ "t": "refuse", "from": me_id, "to": id, "why": why })));
            } else if prev.is_some_and(|a| a.refuse.is_none()) || !has_to_ask {
                effects.extend(self.admit(&id, now_ms));
            }
        }

        let force_publish = std::mem::take(&mut self.rt.local_release);
        if p.timeline.held && self.rt.loading_budget.active.is_none() && self.rt.stall_budget.active.is_none() {
            if let Some((start, was_loading)) = self.rt.held_at {
                if self.resolve_hold_kind(was_loading) {
                    self.rt.loading_budget.adopt(start, now_ms, LOADING_HOLD_MAX_MS, LOADING_BUDGET_MS);
                } else {
                    self.rt.stall_budget.adopt(start, now_ms, ROOM_HOLD_MS, STALL_BUDGET_MS);
                }
                if self.rt.loading_budget.active.is_none() && self.rt.stall_budget.active.is_none() {
                    self.record_hold_cooldown(now_ms.max(start));
                }
            }
        }

        // Waiting is for initial loading. Joining a running movie cannot restart
        // the startup grace period, even if a series of guests arrive in turn.
        for m in &members {
            let current = m.id() == me_id || self.rt.presence_at.get(m.id()).is_some_and(|t| *t >= self.rt.media_since);
            let is_waiting = self.is_waiting(m, now_ms);
            if current && !is_waiting || m.presence.away || m.lost {
                self.rt.awaited.remove(m.id());
            }
            if wait_rule && current && is_waiting {
                if now_ms - self.rt.media_since < JOIN_TIMEOUT_MS || self.rt.awaited.contains(m.id()) {
                    self.rt.waiting_since.entry(m.id().to_owned()).or_insert(now_ms);
                }
            } else {
                self.rt.waiting_since.remove(m.id());
            }
        }
        self.rt.waiting_since.retain(|id, _| members.iter().any(|m| m.id() == id));
        self.rt.awaited.retain(|id| members.iter().any(|m| m.id() == id));
        let is_unsaid = |id: &String| self.rt.presence_at.get(id).is_none_or(|t| *t < self.rt.media_since);
        let gated = wait_rule && now_ms - self.rt.media_since < START_GATE_MS && self.rt.awaited.iter().any(is_unsaid);
        let waiting =
            (gated || !self.rt.waiting_since.is_empty()) && now_ms - self.rt.media_since < LOADING_HOLD_MAX_MS;
        let was_loading_active = self.rt.loading_budget.active.is_some();
        // What ended a moment ago was about another video.
        let is_first = !self.rt.was_gated;
        let in_cooldown = !is_first && self.rt.hold_cooldown_until.is_some_and(|until| now_ms < until);
        let loading = self.rt.loading_budget.update(
            now_ms,
            waiting && (was_loading_active || !in_cooldown),
            LOADING_HOLD_MAX_MS,
            LOADING_BUDGET_MS,
            if is_first { 0.0 } else { LOADING_COOLDOWN_MS },
        );
        self.rt.was_gated |= loading;
        if was_loading_active && !loading {
            self.record_hold_cooldown(now_ms);
        }

        let stalled = self.stalls_held(&members, stall_rule, now_ms);
        let was_stall_active = self.rt.stall_budget.active.is_some();
        let in_cooldown = self.rt.hold_cooldown_until.is_some_and(|until| now_ms < until);
        let stall_hold = self.rt.stall_budget.update(
            now_ms,
            !loading && !stalled.is_empty() && (was_stall_active || !in_cooldown),
            ROOM_HOLD_MS,
            STALL_BUDGET_MS,
            ROOM_COOLDOWN_MS,
        );
        if was_stall_active && !stall_hold {
            self.record_hold_cooldown(now_ms);
        }
        let hold = loading || stall_hold;
        if !force_publish && hold == p.timeline.held {
            return;
        }
        if p.timeline.by != me_id && since(self.rt.hold_told, now_ms) < HOLD_FLIP_MS {
            self.rt.local_release = force_publish;
            return;
        }
        self.rt.hold_told = Some(now_ms);
        let position = (hold && !loading).then(|| self.stall_position(&stalled, &p, now_ms));
        effects
            .extend(self.party_act(ActPatch { held: Some(hold), position, ..Default::default() }, now_ms, wall_ms).1);
    }

    fn stalls_held(&mut self, members: &[Member], on: bool, now_ms: f64) -> Vec<Member> {
        let stalling: Vec<Member> = if on {
            members
                .iter()
                .filter(|m| self.is_stalled(m, now_ms) && !m.presence.waiting && !m.presence.away && !m.lost)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        self.rt.stall_since.retain(|id, _| stalling.iter().any(|m| m.id() == id));
        self.rt.stall_holds.retain(|_, holds| {
            holds.retain(|t| now_ms - *t < STALL_WINDOW_MS);
            !holds.is_empty()
        });
        let mut out = Vec::new();
        for m in stalling {
            let Some(&since) = self.rt.stall_since.get(m.id()) else {
                self.rt.stall_since.insert(m.id().to_owned(), now_ms);
                continue;
            };
            if now_ms - since < STALL_SETTLE_MS || now_ms - since >= STALL_HOLD_MAX_MS {
                continue;
            }
            let holds = self.rt.stall_holds.entry(m.id().to_owned()).or_default();
            if holds.contains(&since) || holds.len() < STALL_HOLDS_MAX {
                if !holds.contains(&since) {
                    holds.push(since);
                }
                out.push(m);
            }
        }
        out
    }

    /// Whoever says where they are in the film has it, even if their entry is late to say so.
    fn is_waiting(&self, m: &Member, now_ms: f64) -> bool {
        let plays = || {
            self.state.as_ref().is_some_and(|st| {
                st.positions.get(m.id()).is_some_and(|at| {
                    st.playback.as_ref().is_some_and(|p| at.video_id == p.timeline.media.video_id)
                        && at.stalled == Some(false)
                        && now_ms - at.at_ms < STALL_FRESH_MS
                        && self.rt.presence_at.get(m.id()).is_none_or(|t| at.at_ms > *t)
                })
            })
        };
        m.presence.waiting && !m.presence.away && !m.lost && !plays()
    }

    fn is_stalled(&self, m: &Member, now_ms: f64) -> bool {
        let Some(st) = &self.state else { return false };
        if st.me == m.id() {
            return m.presence.buffering;
        }
        st.positions
            .get(m.id())
            .filter(|at| {
                st.playback.as_ref().is_some_and(|p| at.video_id == p.timeline.media.video_id)
                    && now_ms - at.at_ms < STALL_FRESH_MS
                    && self.rt.presence_at.get(m.id()).is_none_or(|t| at.at_ms > *t)
            })
            .and_then(|at| at.stalled)
            .unwrap_or_else(|| {
                m.presence.buffering && self.rt.presence_at.get(m.id()).is_some_and(|t| *t >= self.rt.media_since)
            })
    }

    fn stall_position(&self, stalled: &[Member], p: &Playback, now_ms: f64) -> f64 {
        let room = p.expected_position(now_ms);
        let Some(st) = &self.state else { return room };
        stalled
            .iter()
            .filter_map(|m| st.positions.get(m.id()))
            .filter(|at| {
                at.video_id == p.timeline.media.video_id
                    && now_ms - at.at_ms < STALL_FRESH_MS
                    && at.paused
                    && at.stalled != Some(false)
                    && room > at.position
            })
            .map(|at| at.position.max(room - STALL_REWIND_MAX))
            .reduce(f64::min)
            .unwrap_or(room)
    }

    fn describe_change(&mut self, prev: &Playback, next: &Playback, now_ms: f64) {
        if next.timeline.held != prev.timeline.held {
            return;
        }
        let who = self.state_member(&next.timeline.by);
        let msg = if prev.timeline.media.video_id != next.timeline.media.video_id {
            next.timeline
                .media
                .label
                .as_ref()
                .map_or_else(|| "changed what's playing".into(), |l| format!("put on {l}"))
        } else if prev.timeline.media != next.timeline.media {
            return;
        } else if prev.timeline.paused != next.timeline.paused {
            if next.timeline.paused { "paused" } else { "resumed" }.into()
        } else if (next.timeline.position - prev.expected_position(now_ms)).abs() > 3.0 {
            format!("jumped to {}", format_time(next.timeline.position))
        } else {
            return;
        };
        self.push_note(who, &msg, false, now_ms);
    }

    fn note_left(&mut self, member: Member, now_ms: f64) {
        if self.state.as_ref().is_some_and(|s| !s.quiet) {
            self.push_note(Some(member), "left", false, now_ms);
        }
    }

    fn push_note(&mut self, who: Option<Member>, text: &str, system: bool, now_ms: f64) {
        self.note_id += 1;
        let id = self.note_id;
        if let Some(st) = &mut self.state {
            push_capped(
                &mut st.notes,
                3,
                PartyNote { id, who, text: text.to_owned(), system, expires_at: now_ms + NOTE_MS },
            );
            self.bump_rev();
        }
    }

    fn push_reaction(&mut self, from: &str, emoji: &str, now_ms: f64) {
        self.reaction_id += 1;
        let (id, who) = (self.reaction_id, self.find_member(from));
        if let Some(st) = &mut self.state {
            push_capped(
                &mut st.reactions,
                REACTION_MAX,
                PartyReaction {
                    id,
                    from: from.to_owned(),
                    who,
                    emoji: emoji.to_owned(),
                    expires_at: now_ms + REACTION_MS,
                },
            );
            self.bump_rev();
        }
    }

    fn push_chat(&mut self, id: String, from: &str, text: String, wall_ms: f64) {
        if self.state.as_ref().is_some_and(|s| s.chat.iter().any(|c| c.id == id)) {
            return;
        }
        let who = self.find_member(from);
        if let Some(st) = &mut self.state {
            push_capped(
                &mut st.chat,
                CHAT_MAX,
                PartyChatMessage { id, from: from.to_owned(), who, text, at_wall_ms: wall_ms },
            );
            self.bump_rev();
        }
    }
}

fn new_presence(id: String, name: String, avatar: String, joined_at: f64, knock: bool) -> PartyPresence {
    PartyPresence {
        id,
        name,
        avatar,
        joined_at,
        waiting: knock,
        away: false,
        buffering: false,
        knock,
        seq: 1,
        who: None,
    }
}

fn push_capped<T>(v: &mut Vec<T>, max: usize, item: T) {
    if v.len() >= max {
        v.remove(0);
    }
    v.push(item);
}

fn advance_timer(slot: &mut Option<f64>, now_ms: f64, step: f64) -> bool {
    let Some(t) = slot.as_mut() else { return false };
    if !now_ms.is_finite() || !step.is_finite() || step <= 0.0 {
        return false;
    }
    if !t.is_finite() {
        *t = now_ms + step;
        return false;
    }
    if now_ms < *t {
        return false;
    }
    *t = now_ms + (step - (now_ms - *t).rem_euclid(step));
    true
}

fn describe_timeline(tl: &Timeline) -> String {
    format!(
        "v{} by {}: {}{} at {:.1} s",
        tl.v,
        tag(Some(&tl.by)),
        if tl.paused { "paused" } else { "playing" },
        if tl.held { ", held" } else { "" },
        tl.position
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlocking_with_approve_does_not_auto_admit_previously_locked_knocker() {
        let mut room = PartyRoom::new();
        let media = PartyMedia {
            kind: "movie".into(),
            meta_id: "tt0000001".into(),
            video_id: "tt0000001".into(),
            label: None,
            hint: None,
            url: None,
        };
        let _ = room.start_party(
            Some("LOCK22".into()),
            "host-1".into(),
            "Host".into(),
            "amber".into(),
            media,
            0.0,
            false,
            1000.0,
        );
        let _ = room.handle_connection(ConnectionEvent::Joined, None, 1100.0);
        let _ = room.set_rules(
            RulesPatch { locked: Some(true), approve: Some(true), ..Default::default() },
            1200.0,
            1200.0,
        );

        let host_p = new_presence("host-1".into(), "Host".into(), "amber".into(), 1000.0, false);
        let knocker_p = new_presence("guest-1".into(), "Guest".into(), "jade".into(), 1300.0, true);
        let fx_locked = room.handle_presence(vec![host_p.clone(), knocker_p.clone()], 1300.0, 1300.0);
        assert!(fx_locked.iter().any(|fx| matches!(
            fx,
            RoomEffect::Send(v) if v.get("t").and_then(Value::as_str) == Some("refuse")
                && v.get("to").and_then(Value::as_str) == Some("guest-1")
                && v.get("why").and_then(Value::as_str) == Some("locked")
        )));

        // Unlock while keeping approve = true: knocker must NOT be auto-admitted after DUTY_MS.
        let _ = room.set_rules(RulesPatch { locked: Some(false), ..Default::default() }, 1400.0, 1400.0);
        let fx_unlocked = room.tick(1400.0 + DUTY_MS + 500.0, 1400.0 + DUTY_MS + 500.0);
        assert!(!fx_unlocked.iter().any(|fx| matches!(
            fx,
            RoomEffect::Send(v) if v.get("t").and_then(Value::as_str) == Some("admit")
                && v.get("to").and_then(Value::as_str) == Some("guest-1")
        )));
    }

    #[test]
    fn non_host_cannot_hijack_host_or_kick_host_via_forged_rules_host() {
        let mut room = PartyRoom::new();
        let media = PartyMedia {
            kind: "movie".into(),
            meta_id: "tt0000001".into(),
            video_id: "tt0000001".into(),
            label: None,
            hint: None,
            url: None,
        };
        let _ = room.start_party(
            Some("HOST11".into()),
            "host-1".into(),
            "Host".into(),
            "amber".into(),
            media,
            0.0,
            false,
            1000.0,
        );
        let _ = room.handle_connection(ConnectionEvent::Joined, None, 1100.0);
        let _ = room.set_rules(RulesPatch::default(), 1200.0, 1200.0);
        let base_v = room.state().unwrap().rules.v;

        let host_p = new_presence("host-1".into(), "Host".into(), "amber".into(), 1000.0, false);
        let guest_p = new_presence("guest-1".into(), "Guest".into(), "jade".into(), 1300.0, false);
        let _ = room.handle_presence(vec![host_p, guest_p], 1300.0, 1300.0);

        // Non-host guest broadcasts forged rules with strictly higher version claiming rules.host = "guest-1" and kicking "host-1".
        let forged = json!({
            "t": "rules",
            "from": "guest-1",
            "rules": {
                "v": base_v + 1,
                "host": "guest-1",
                "locked": true,
                "control": "host",
                "wait": true,
                "stall": false,
                "approve": false,
                "out": ["host-1"]
            }
        });
        let fx = room.handle_message(&forged, 1400.0, 1400.0);
        assert!(fx.is_empty(), "forged rules must not trigger exit or outbound effects: {fx:?}");
        let st = room.state().expect("host must remain in party");
        assert_eq!(st.host_id.as_deref(), Some("host-1"));
        assert_eq!(st.rules.v, base_v);
        assert!(!st.rules.locked);
        assert!(st.rules.out.is_empty());

        // Legitimate host transfer via make_host still allows the new host to update rules.
        let _ = room.make_host("guest-1", 1500.0, 1500.0);
        let after_transfer_v = room.state().unwrap().rules.v;
        assert_eq!(room.state().unwrap().host_id.as_deref(), Some("guest-1"));
        let legit_next = json!({
            "t": "rules",
            "from": "guest-1",
            "rules": {
                "v": after_transfer_v + 1,
                "host": "guest-1",
                "locked": true,
                "control": "host",
                "wait": true,
                "stall": false,
                "approve": false,
                "out": []
            }
        });
        let _ = room.handle_message(&legit_next, 1600.0, 1600.0);
        let st = room.state().unwrap();
        assert_eq!(st.rules.v, after_transfer_v + 1);
        assert!(st.rules.locked);
    }

    fn host() -> PartyRoom {
        let media = PartyMedia {
            kind: "series".into(),
            meta_id: "show".into(),
            video_id: "one".into(),
            hint: None,
            label: None,
            url: None,
        };
        let mut r = PartyRoom::new();
        r.start_party(Some("TEST42".into()), "h".into(), "H".into(), String::new(), media, 50.0, false, 0.0);
        r.handle_connection(ConnectionEvent::Joined, None, 0.0);
        r
    }

    fn presence(id: &str, joined: f64) -> PartyPresence {
        new_presence(id.into(), id.into(), String::new(), joined, false)
    }

    #[test]
    fn same_revision_heartbeat_and_relay_cannot_reanchor() {
        let mut r = host();
        r.handle_presence(vec![presence("g", 10.0)], 1.0, 1.0);
        let mut tl = r.state().unwrap().playback.as_ref().unwrap().timeline.clone();
        tl.v = 2;
        tl.by = "g".into();
        r.handle_message(&json!({"t":"state","from":"g","tl":tl}), 100.0, 100.0);
        let before = r.expected_position(6000.0);
        for pos in [0.0, 900.0] {
            tl.position = pos;
            assert!(r.handle_message(&json!({"t":"state","from":"g","tl":tl}), 5000.0, 0.0).is_empty());
            assert_eq!(r.expected_position(6000.0), before);
        }
    }

    #[test]
    fn stale_guest_rules_cannot_override_initial_host_or_bypass_approval() {
        let mut guest = PartyRoom::new();
        guest.join_party("TEST42", "me".into(), String::new(), String::new(), 0.0, 0.0).unwrap();
        guest.handle_connection(ConnectionEvent::Joined, None, 0.0);
        let host_rules = RoomRules { host: Some("h".into()), approve: true, v: 2, ..Default::default() };
        let stale = RoomRules { host: Some("g".into()), v: 1, ..Default::default() };
        for (from, rules) in [("g", stale), ("h", host_rules.clone())] {
            guest.handle_message(&json!({"t":"rules","from":from,"rules":rules}), 50.0, 50.0);
        }
        let tl = host().state().unwrap().playback.as_ref().unwrap().timeline.clone();
        guest.handle_message(&json!({"t":"state","from":"h","tl":tl}), 60.0, 60.0);
        assert!(guest.state().unwrap().knocking);
        guest.handle_presence(vec![presence("g", 10.0), presence("h", 0.0)], 100.0, 100.0);
        assert_eq!(guest.state().unwrap().rules, host_rules);
        guest.handle_message(&json!({"t":"bye","from":"g"}), 120.0, 120.0);
        guest.handle_message(&json!({"t":"bye","from":"h"}), 140.0, 140.0);
        assert!(guest.rt.join_timeout_at.is_some());
        assert!(guest.state().unwrap().knocking);
    }

    #[test]
    fn local_patch_resets_held_once_and_rejects_nonfinite_positions() {
        let mut r = host();
        r.handle_presence(vec![PartyPresence { waiting: true, ..presence("g", 10.0) }], 100.0, 500.0);
        assert!(r.state().unwrap().playback.as_ref().unwrap().timeline.held);
        let (ok, fx) = r.party_act(ActPatch { paused: Some(true), ..Default::default() }, 200.0, 60_000.0);
        assert!(ok);
        assert_eq!(fx.iter().filter(|e| matches!(e,RoomEffect::Send(m) if m["t"]=="state")).count(), 1);
        assert!(!r.state().unwrap().playback.as_ref().unwrap().timeline.held);
        let prev = r.state_rev();
        for pos in [f64::NAN, f64::INFINITY] {
            assert_eq!(
                r.party_act(ActPatch { position: Some(pos), ..Default::default() }, 300.0, 300.0),
                (false, Vec::new())
            );
        }
        assert_eq!(r.state_rev(), prev);
    }

    #[test]
    fn presence_recovery_has_priority_and_a_new_session_can_reuse_an_id() {
        let mut r = host();
        r.rt.entry_sent = vec![0.0; PRESENCE_MAX];
        r.set_buffering(true, 10.0);
        let fx = r.set_buffering(false, 20.0);
        assert!(matches!(fx.as_slice(),[RoomEffect::Track(m)] if !m.buffering));
        let fx = r.handle_connection(ConnectionEvent::Joined, None, 30.0);
        assert!(fx.iter().any(|e| matches!(e, RoomEffect::Track(_))));
        r.handle_presence(vec![presence("g", 10.0)], 40.0, 0.0);
        r.handle_message(&json!({"t":"bye","from":"g"}), 50.0, 0.0);
        r.handle_presence(vec![presence("g", 10.0)], 60.0, 0.0);
        assert!(!r.in_room("g"));
        r.handle_presence(vec![presence("g", 70.0)], 70.0, 0.0);
        assert!(r.in_room("g"));
    }

    #[test]
    fn timer_wake_and_reconnect_are_bounded() {
        let mut t = Some(3.0);
        assert!(!advance_timer(&mut t, f64::INFINITY, 2.0));
        assert!(advance_timer(&mut t, 1_000_000_000_000.0, 2.0));
        assert_eq!(t, Some(1_000_000_000_001.0));
        let mut r = host();
        r.handle_presence(vec![presence("g", 5.0)], 10.0, 10.0);
        r.tick(60_000.0, -60_000.0);
        assert!(!r.state_member("g").unwrap().lost);
        let error = ConnectionEvent::Error { setup: false };
        assert_eq!(r.handle_connection(error, None, 61_000.0), vec![RoomEffect::Reconnect]);
        assert!(r.handle_connection(error, None, 61_100.0).is_empty());
        assert!(r.tick(61_200.0, 0.0).is_empty());
        assert_eq!(r.tick(62_700.0, 0.0), vec![RoomEffect::Reconnect]);
        assert!(r.tick(63_000.0, 0.0).is_empty());
    }

    #[test]
    fn stall_reports_respect_recency_media_and_self_buffering() {
        let mut r = host();
        let mut guest = presence("g", 10.0);
        r.handle_presence(vec![guest.clone()], 100.0, 0.0);
        let report = json!({"t":"at","from":"g","videoId":"one","stalled":true,"paused":true,"position":1.0});
        r.handle_message(&report, 500.0, 0.0);
        let member = r.state_member("g").unwrap();
        assert!(r.is_stalled(&member, 600.0));
        let pb = r.state().unwrap().playback.clone().unwrap();
        let pos = r.stall_position(std::slice::from_ref(&member), &pb, 600.0);
        assert!(pos >= pb.expected_position(600.0) - STALL_REWIND_MAX);
        assert_eq!(r.stall_position(std::slice::from_ref(&member), &pb, 7000.0), pb.expected_position(7000.0));
        guest.seq += 1;
        r.handle_presence(vec![guest], 900.0, 0.0);
        assert!(!r.is_stalled(&member, 1000.0));
        r.handle_message(
            &json!({"videoId":"two","t":"at","from":"g","stalled":true,"paused":true,"position":40.0}),
            2000.0,
            0.0,
        );
        assert!(!r.is_stalled(&member, 2100.0));
        r.set_buffering(true, 2200.0);
        assert!(r.is_stalled(&r.state_member("h").unwrap(), 2200.0));
    }

    #[test]
    fn non_host_hold_lease_budget_carryover_and_mid_hold_adoption() {
        // Part 1: Non-host expires a stuck hold at HOLD_LEASE_MS, sends hello, clears local_release on newer rev,
        // and carries elapsed hold into HoldBudget on promotion.
        let mut guest = PartyRoom::new();
        guest.join_party("HOLD11", "g1".into(), "G1".into(), String::new(), 0.0, 0.0).unwrap();
        guest.handle_connection(ConnectionEvent::Joined, None, 0.0);
        let h_p = presence("h", 0.0);
        let g1_p = presence("g1", 10.0);
        let g2_p = PartyPresence { waiting: true, ..presence("g2", 20.0) };
        guest.handle_presence(vec![h_p.clone(), g1_p.clone(), g2_p.clone()], 100.0, 100.0);
        guest.handle_message(&json!({"t": "admit", "from": "h", "to": "g1"}), 110.0, 110.0);
        let rules = RoomRules { v: 1, host: Some("h".into()), wait: true, stall: true, ..Default::default() };
        guest.handle_message(&json!({"t": "rules", "from": "h", "rules": rules}), 120.0, 120.0);

        let media = PartyMedia {
            kind: "series".into(),
            meta_id: "show".into(),
            video_id: "one".into(),
            hint: None,
            label: None,
            url: None,
        };
        let held_tl = Timeline {
            v: 2,
            by: "h".into(),
            media: media.clone(),
            paused: false,
            held: true,
            position: 50.0,
            lag: 0.0,
        };
        guest.handle_message(&json!({"t": "state", "from": "h", "tl": held_tl}), 1_000.0, 1_000.0);
        assert!(guest.state().unwrap().playback.as_ref().unwrap().timeline.held);

        // Just before HOLD_LEASE_MS: still held.
        guest.tick(1_000.0 + HOLD_LEASE_MS - 100.0, 1_000.0 + HOLD_LEASE_MS - 100.0);
        assert!(guest.state().unwrap().playback.as_ref().unwrap().timeline.held);

        // At HOLD_LEASE_MS: locally released, at_ms reset to now, hello emitted, loading_budget recorded.
        let fx = guest.tick(1_000.0 + HOLD_LEASE_MS, 1_000.0 + HOLD_LEASE_MS);
        let pb = guest.state().unwrap().playback.as_ref().unwrap();
        assert!(!pb.timeline.held);
        assert_eq!(pb.expected_position(1_000.0 + HOLD_LEASE_MS), 50.0);
        assert!(guest.rt.local_release);
        assert!(fx.iter().any(|e| matches!(e, RoomEffect::Send(v) if v["t"] == "hello")));
        assert_eq!(guest.rt.loading_budget.completed.len(), 1);

        // A genuinely newer revision clears local_release.
        let newer = Timeline {
            v: 3,
            by: "h".into(),
            media: media.clone(),
            paused: false,
            held: false,
            position: 55.0,
            lag: 0.0,
        };
        guest.handle_message(&json!({"t": "state", "from": "h", "tl": newer}), 14_000.0, 14_000.0);
        assert!(!guest.rt.local_release);

        // Part 2: Prior observed hold + mid-hold host departure carry over used budget AND adopt
        // remaining allowance from original hold start (rather than granting a fresh 12s/20s).
        let mut mid = PartyRoom::new();
        mid.join_party("HOLD22", "g1".into(), "G1".into(), String::new(), 0.0, 10.0).unwrap();
        mid.handle_connection(ConnectionEvent::Joined, None, 0.0);
        mid.handle_presence(vec![h_p.clone(), g1_p.clone()], 50.0, 50.0);
        mid.handle_message(&json!({"t": "admit", "from": "h", "to": "g1"}), 60.0, 60.0);
        mid.handle_message(&json!({"t": "rules", "from": "h", "rules": rules}), 70.0, 70.0);
        mid.handle_presence(vec![h_p.clone(), g1_p.clone(), g2_p.clone()], 100.0, 100.0);
        // Observe a 9s loading hold on episode 1 (1_000..10_000), leaving 11s of LOADING_BUDGET_MS (20s).
        mid.handle_message(&json!({"t": "state", "from": "h", "tl": held_tl}), 1_000.0, 1_000.0);
        let rel1 = Timeline {
            v: 3,
            by: "h".into(),
            media: media.clone(),
            paused: false,
            held: false,
            position: 50.0,
            lag: 0.0,
        };
        mid.handle_message(&json!({"t": "state", "from": "h", "tl": rel1}), 10_000.0, 10_000.0);
        // Episode 2 starts at 17_000 (past 6s cooldown); host holds at 17_500, then leaves at 22_000.
        let media2 = PartyMedia { video_id: "two".into(), ..media };
        let ep2 = Timeline {
            v: 4,
            by: "h".into(),
            media: media2.clone(),
            paused: false,
            held: false,
            position: 0.0,
            lag: 0.0,
        };
        mid.handle_message(&json!({"t": "state", "from": "h", "tl": ep2}), 17_000.0, 17_000.0);
        let g2_wait2 = PartyPresence { seq: 2, waiting: true, ..g2_p };
        mid.handle_presence(vec![h_p, g1_p, g2_wait2], 17_200.0, 17_200.0);
        let ep2_held =
            Timeline { v: 5, by: "h".into(), media: media2, paused: false, held: true, position: 0.0, lag: 0.0 };
        mid.handle_message(&json!({"t": "state", "from": "h", "tl": ep2_held}), 17_500.0, 17_500.0);
        mid.handle_message(&json!({"t": "bye", "from": "h"}), 22_000.0, 22_000.0);
        assert_eq!(mid.state().unwrap().host_id.as_deref(), Some("g1"));
        assert!(mid.state().unwrap().playback.as_ref().unwrap().timeline.held);
        // The new host goes on with the hold from where it began, so it ends with the video's own limit.
        let end = 17_000.0 + LOADING_HOLD_MAX_MS;
        let mut rel_fx = Vec::new();
        mid.host_duty(end - 100.0, end, &mut rel_fx);
        assert!(mid.state().unwrap().playback.as_ref().unwrap().timeline.held);
        mid.host_duty(end, end, &mut rel_fx);
        assert!(!mid.state().unwrap().playback.as_ref().unwrap().timeline.held);
        assert!(rel_fx
            .iter()
            .any(|e| matches!(e, RoomEffect::Send(v) if v["t"] == "state" && v["tl"]["held"] == false)));
    }

    #[test]
    fn huge_jump_refusal_tracks_rejected_and_relay_tie_breaks_strictly() {
        let mut h = host();
        let mut peer = PartyRoom::new();
        peer.join_party("TEST42", "p2".into(), "P2".into(), String::new(), 0.0, 0.0).unwrap();
        peer.handle_connection(ConnectionEvent::Joined, None, 0.0);
        let list = vec![presence("h", 0.0), presence("p1", 10.0), presence("p2", 20.0)];
        h.handle_presence(list.clone(), 100.0, 100.0);
        peer.handle_presence(list.clone(), 100.0, 100.0);
        peer.handle_message(&json!({"t": "admit", "from": "h", "to": "p2"}), 110.0, 110.0);
        let base_tl = h.state().unwrap().playback.as_ref().unwrap().timeline.clone();
        peer.handle_message(&json!({"t": "state", "from": "h", "tl": base_tl}), 120.0, 120.0);

        // Same (v, by) relay must return false in relay_takes.
        assert!(!peer.relay_takes("h", peer.state().unwrap().playback.as_ref(), &base_tl));

        // Huge jump (> V_JUMP_MAX) refused by host is recorded on both host and peer.
        let huge = Timeline { v: base_tl.v + V_JUMP_MAX + 30, by: "p1".into(), position: 999.0, ..base_tl.clone() };
        let huge_msg = json!({"t": "state", "from": "p1", "tl": huge});
        let refusal_fx = h.handle_message(&huge_msg, 500.0, 500.0);
        let refusal = refusal_fx
            .into_iter()
            .find_map(|fx| match fx {
                RoomEffect::Send(v) if v["t"] == "state" && v.get("no").is_some() => Some(v),
                _ => None,
            })
            .expect("host must refuse huge jump");
        peer.handle_message(&refusal, 550.0, 550.0);
        assert_eq!(h.rt.rejected.get("p1").copied(), Some(huge.v));
        assert_eq!(peer.rt.rejected.get("p1").copied(), Some(huge.v));

        // Advance room to base_tl.v + 40 so huge.v is now inside V_JUMP_MAX.
        let advanced = Timeline { v: base_tl.v + 40, by: "h".into(), position: 120.0, ..base_tl.clone() };
        peer.handle_message(&json!({"t": "state", "from": "h", "tl": advanced}), 1_000.0, 1_000.0);
        // Delayed duplicate of the refused huge jump must STILL be rejected on peer!
        peer.handle_message(&huge_msg, 1_100.0, 1_100.0);
        assert_eq!(peer.state().unwrap().playback.as_ref().unwrap().timeline.v, advanced.v);
        assert_eq!(peer.state().unwrap().playback.as_ref().unwrap().timeline.by, "h");

        // Rejoin with newer joinedAt clears rejected entry.
        peer.handle_presence(vec![presence("h", 0.0), presence("p1", 2_000.0), presence("p2", 20.0)], 2_000.0, 2_000.0);
        assert!(!peer.rt.rejected.contains_key("p1"));
    }
}
