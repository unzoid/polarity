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
    RoomRules, Timeline, TimelineRef, OUT_MAX, PARTY_REACTIONS, V_JUMP_MAX,
};

pub const HOLD_MAX_MS: f64 = 30_000.0;
pub const STALL_SETTLE_MS: f64 = 500.0;
pub const STALL_HOLD_MAX_MS: f64 = 20_000.0;
pub const STALL_HOLDS_MAX: usize = 3;
pub const STALL_WINDOW_MS: f64 = 120_000.0;
pub const STALL_REWIND_MAX: f64 = 10.0;
pub const HEARTBEAT_MS: f64 = 10_000.0;
pub const PAUSED_HEARTBEAT_MS: f64 = 30_000.0;
pub const RULES_HEARTBEAT_MS: f64 = 60_000.0;
pub const PING_MS: f64 = 5_000.0;
pub const STEADY_PING_MS: f64 = 8_000.0;
pub const LIVE_MS: f64 = 12_000.0;
pub const GHOST_MS: f64 = 20_000.0;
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
    let rng = SystemRandom::new();
    let _ = rng.fill(&mut buf);
    buf.iter().map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char).collect()
}

fn tag(id: Option<&str>) -> String {
    match id {
        Some(s) if !s.is_empty() => s.chars().take(6).collect(),
        _ => "?".into(),
    }
}

fn format_time(sec: f64) -> String {
    let total = sec.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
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
            MemberStatus::Disconnected => "Disconnected",
            MemberStatus::Reconnecting => "Reconnecting",
            MemberStatus::Away => "Away",
            MemberStatus::Loading => "Loading",
            MemberStatus::Buffering => "Buffering",
            MemberStatus::Paused => "Paused",
            MemberStatus::Watching => "Watching",
        }
    }
}

pub fn member_status(m: &Member, playback: Option<&Playback>) -> MemberStatus {
    if m.lost {
        return MemberStatus::Disconnected;
    }
    if m.reconnecting {
        return MemberStatus::Reconnecting;
    }
    if m.presence.away {
        return MemberStatus::Away;
    }
    if m.presence.waiting {
        return MemberStatus::Loading;
    }
    if m.presence.buffering {
        return MemberStatus::Buffering;
    }
    if playback.is_some_and(|p| p.timeline.paused) {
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

/// Pure deterministic Watch Party room state machine.
pub struct PartyRoom {
    state: Option<PartyState>,
    self_member: Option<PartyPresence>,
    rtts: VecDeque<f64>,
    place_in_line: bool,
    waiting_since: HashMap<String, f64>,
    stall_since: HashMap<String, f64>,
    stall_holds: HashMap<String, Vec<f64>>,
    pending_join: bool,
    join_timeout_at: Option<f64>,
    note_id: u64,
    reaction_id: u64,
    last_reaction_at: f64,
    presence_seen: bool,
    early_relay: Option<Value>,
    listed: Vec<Member>,
    missing: HashMap<String, MissingEntry>,
    stale_since: Option<f64>,
    ghosts: HashSet<String>,
    left: HashSet<String>,
    room_seen: bool,
    heard: HashMap<String, f64>,
    pinged: HashMap<String, u64>,
    asked: HashMap<String, f64>,
    last_renew: f64,
    unanswered: u32,
    last_hello: f64,
    join_started: f64,
    last_answer: f64,
    answered: HashMap<String, AnsweredEntry>,
    quiet: bool,
    exit: Option<PartyExit>,
    exit_id: u64,
    rules_by: String,
    last_control_note: f64,
    entry_sent: Vec<f64>,
    pending_entry_at: Option<f64>,
    unconfirmed: u32,
    sent_seq: u64,
    refused_v: u64,
    admitted: HashSet<String>,
    known: HashMap<String, Member>,
    next_ping_at: f64,
    next_heartbeat_at: f64,
    next_rules_heartbeat_at: f64,
    last_rules_sent_v: u64,
    paused_hb_sent_v: Option<u64>,
    next_duty_at: f64,
    state_rev: u64,
    logs: VecDeque<String>,
    log_start_ms: f64,
}

impl Default for PartyRoom {
    fn default() -> Self {
        Self::new()
    }
}

impl PartyRoom {
    pub fn new() -> Self {
        Self {
            state: None,
            self_member: None,
            rtts: VecDeque::new(),
            place_in_line: false,
            waiting_since: HashMap::new(),
            stall_since: HashMap::new(),
            stall_holds: HashMap::new(),
            pending_join: false,
            join_timeout_at: None,
            note_id: 0,
            reaction_id: 0,
            last_reaction_at: f64::NEG_INFINITY,
            presence_seen: false,
            early_relay: None,
            listed: Vec::new(),
            missing: HashMap::new(),
            stale_since: None,
            ghosts: HashSet::new(),
            left: HashSet::new(),
            room_seen: false,
            heard: HashMap::new(),
            pinged: HashMap::new(),
            asked: HashMap::new(),
            last_renew: f64::NEG_INFINITY,
            unanswered: 0,
            last_hello: f64::NEG_INFINITY,
            join_started: 0.0,
            last_answer: f64::NEG_INFINITY,
            answered: HashMap::new(),
            quiet: false,
            exit: None,
            exit_id: 0,
            rules_by: String::new(),
            last_control_note: f64::NEG_INFINITY,
            entry_sent: Vec::new(),
            pending_entry_at: None,
            unconfirmed: 0,
            sent_seq: 0,
            refused_v: 0,
            admitted: HashSet::new(),
            known: HashMap::new(),
            next_ping_at: f64::INFINITY,
            next_heartbeat_at: f64::INFINITY,
            next_rules_heartbeat_at: f64::INFINITY,
            last_rules_sent_v: 0,
            paused_hb_sent_v: None,
            next_duty_at: f64::INFINITY,
            state_rev: 0,
            logs: VecDeque::new(),
            log_start_ms: 0.0,
        }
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
        let at = st.positions.get(member_id)?;
        if at.video_id != p.timeline.media.video_id {
            return None;
        }
        let theirs = if at.paused || p.timeline.paused || p.timeline.held {
            at.position
        } else {
            at.position + (now_ms - at.at_ms) / 1000.0
        };
        let gap = p.expected_position(now_ms) - theirs;
        (gap > BEHIND_SHOWN).then_some(gap)
    }

    fn say(&mut self, now_ms: f64, line: impl Into<String>) {
        let elapsed = ((now_ms - self.log_start_ms).max(0.0)) / 1000.0;
        let entry = format!("[{elapsed:6.1}s] {}", line.into());
        if self.logs.len() >= 250 {
            self.logs.pop_front();
        }
        self.logs.push_back(entry);
    }

    pub fn party_log(&self, about: &[String]) -> String {
        let mut lines: Vec<String> = about.to_vec();
        if let Some(st) = &self.state {
            let rtt = self
                .rtts
                .iter()
                .copied()
                .reduce(f64::min)
                .map(|r| format!("{} ms", r.round() as i64))
                .unwrap_or_else(|| "not measured".into());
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
        for l in &self.logs {
            lines.push(l.clone());
        }
        lines.join("\n")
    }

    fn my_lag(&self) -> f64 {
        self.rtts.iter().copied().reduce(f64::min).map(|m| m / 2000.0).unwrap_or(0.08)
    }

    fn is_host(&self) -> bool {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return false;
        };
        !st.knocking && st.host_id.as_deref() == Some(me.id.as_str())
    }

    fn in_room(&self, id: &str) -> bool {
        self.state.as_ref().is_some_and(|st| st.members.iter().any(|m| m.id() == id))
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
        let me = PartyPresence {
            id: member_id.clone(),
            name,
            avatar,
            joined_at: 0.0,
            waiting: false,
            away: false,
            buffering: false,
            knock: false,
            seq: 1,
        };
        let tl = Timeline { v: 1, by: member_id.clone(), media, paused, held: false, position, lag: 0.0 };
        self.self_member = Some(me.clone());
        self.sent_seq = 0;
        self.rules_by = member_id.clone();
        self.logs.clear();
        self.log_start_ms = now_ms;
        self.say(now_ms, format!("started a party as {}; {}", tag(Some(&member_id)), describe_timeline(&tl)));
        self.state = Some(PartyState {
            code: code.clone(),
            status: PartyStatus::Connecting,
            error: None,
            me: member_id.clone(),
            host_id: Some(member_id),
            members: vec![Member::from_presence(me)],
            playback: Some(Playback { timeline: tl, at_ms: now_ms }),
            notes: Vec::new(),
            reactions: Vec::new(),
            chat: Vec::new(),
            rules: RoomRules { v: 1, ..RoomRules::default() },
            knocking: false,
            knockers: Vec::new(),
            positions: HashMap::new(),
            quiet: self.quiet,
            resync: 0,
        });
        self.arm_timers(now_ms);
        self.bump_rev();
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
        let me = PartyPresence {
            id: member_id.clone(),
            name,
            avatar,
            joined_at: wall_ms,
            waiting: true,
            away: false,
            buffering: false,
            knock: true,
            seq: 1,
        };
        self.self_member = Some(me.clone());
        self.sent_seq = 0;
        self.logs.clear();
        self.log_start_ms = now_ms;
        self.say(now_ms, format!("joining as {}", tag(Some(&member_id))));
        self.state = Some(PartyState {
            code: code.clone(),
            status: PartyStatus::Connecting,
            error: None,
            me: member_id,
            host_id: None,
            members: vec![Member::from_presence(me)],
            playback: None,
            notes: Vec::new(),
            reactions: Vec::new(),
            chat: Vec::new(),
            rules: RoomRules::default(),
            knocking: true,
            knockers: Vec::new(),
            positions: HashMap::new(),
            quiet: self.quiet,
            resync: 0,
        });
        self.place_in_line = true;
        self.pending_join = true;
        self.join_started = now_ms;
        self.join_timeout_at = Some(now_ms + JOIN_TIMEOUT_MS);
        self.arm_timers(now_ms);
        self.bump_rev();
        Ok((code, effects))
    }

    pub fn leave_party(&mut self, now_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        if let Some(me) = self.self_member.take() {
            self.say(now_ms, "left the party");
            effects.push(RoomEffect::Send(json!({ "t": "bye", "from": me.id })));
            effects.push(RoomEffect::Close);
        }
        self.clear_runtime();
        if self.pending_join {
            self.pending_join = false;
            effects.push(RoomEffect::JoinFailed("Left the party.".into()));
        }
        if self.state.take().is_some() {
            self.bump_rev();
        }
        effects
    }

    fn clear_runtime(&mut self) {
        self.rtts.clear();
        self.place_in_line = false;
        self.waiting_since.clear();
        self.stall_since.clear();
        self.stall_holds.clear();
        self.join_timeout_at = None;
        self.presence_seen = false;
        self.early_relay = None;
        self.listed.clear();
        self.missing.clear();
        self.stale_since = None;
        self.ghosts.clear();
        self.left.clear();
        self.room_seen = false;
        self.heard.clear();
        self.pinged.clear();
        self.asked.clear();
        self.last_renew = f64::NEG_INFINITY;
        self.unanswered = 0;
        self.last_hello = f64::NEG_INFINITY;
        self.last_answer = f64::NEG_INFINITY;
        self.answered.clear();
        self.rules_by.clear();
        self.entry_sent.clear();
        self.pending_entry_at = None;
        self.unconfirmed = 0;
        self.sent_seq = 0;
        self.refused_v = 0;
        self.admitted.clear();
        self.known.clear();
        self.next_ping_at = f64::INFINITY;
        self.next_heartbeat_at = f64::INFINITY;
        self.next_rules_heartbeat_at = f64::INFINITY;
        self.last_rules_sent_v = 0;
        self.paused_hb_sent_v = None;
        self.next_duty_at = f64::INFINITY;
    }

    fn arm_timers(&mut self, now_ms: f64) {
        self.unanswered = 0;
        self.next_ping_at = now_ms + PING_MS;
        self.next_heartbeat_at = now_ms + HEARTBEAT_MS;
        self.next_rules_heartbeat_at = now_ms + RULES_HEARTBEAT_MS;
        self.last_rules_sent_v = 0;
        self.paused_hb_sent_v = None;
        self.next_duty_at = now_ms + DUTY_MS;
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
                let msg = detail.unwrap_or("");
                self.reopen(
                    &format!(
                        "connection: closed by the server{}: reconnecting",
                        if msg.is_empty() { String::new() } else { format!(" ({msg})") }
                    ),
                    now_ms,
                    &mut effects,
                );
                return effects;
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
                if setup {
                    effects.push(RoomEffect::Close);
                }
                let mut changed = false;
                if let Some(st) = &mut self.state {
                    let next_err = setup.then(|| NOT_SET_UP.to_owned());
                    if st.status != PartyStatus::Error || st.error != next_err {
                        st.status = PartyStatus::Error;
                        st.error = next_err;
                        changed = true;
                    }
                }
                if changed {
                    self.bump_rev();
                }
                return effects;
            }
            ConnectionEvent::Joined => {
                self.say(now_ms, "connection: joined");
                self.unanswered = 0;
                self.unconfirmed = 0;
                self.schedule_entry(0.0, now_ms);
                for m in &self.listed {
                    let prev = self.heard.get(m.id()).copied().unwrap_or(0.0);
                    self.heard.insert(m.id().to_owned(), prev.max(now_ms));
                }
                if !self.ghosts.is_empty() {
                    self.ghosts.clear();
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
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return (false, effects);
        };
        let Some(cur) = &st.playback else {
            return (false, effects);
        };
        if st.knocking {
            return (false, effects);
        }
        if st.rules.control == RoomControl::Host && st.host_id.as_deref() != Some(me.id.as_str()) {
            let tried = patch.paused.is_some()
                || patch.position.is_some()
                || patch.media.as_ref().is_some_and(|m| m.video_id != cur.timeline.media.video_id);
            if tried && now_ms - self.last_control_note > NOTE_MS {
                self.last_control_note = now_ms;
                self.push_note(None, "Only the host controls playback in this party.", true, now_ms);
            }
            return (false, effects);
        }
        let next = Timeline {
            v: cur.timeline.v.max(self.refused_v) + 1,
            by: me.id.clone(),
            media: patch.media.unwrap_or_else(|| cur.timeline.media.clone()),
            paused: patch.paused.unwrap_or(cur.timeline.paused),
            held: patch.held.unwrap_or(cur.timeline.held),
            position: patch.position.unwrap_or_else(|| cur.expected_position(now_ms)),
            lag: self.my_lag(),
        };
        let me_id = me.id.clone();
        if let Some(st) = &mut self.state {
            st.playback = Some(Playback { timeline: next.clone(), at_ms: now_ms });
        }
        self.paused_hb_sent_v = None;
        self.bump_rev();
        self.say(now_ms, format!("sent {}", describe_timeline(&next)));
        effects.push(RoomEffect::Send(json!({ "t": "state", "from": me_id, "tl": next })));
        self.host_duty(now_ms, wall_ms, &mut effects);
        (true, effects)
    }

    pub fn set_waiting(&mut self, waiting: bool, now_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        if self.self_member.as_ref().is_some_and(|m| m.waiting != waiting) {
            if let Some(m) = &mut self.self_member {
                m.waiting = waiting;
                m.seq += 1;
            }
            self.schedule_entry(SETTLE_MS, now_ms);
            self.refresh_members(now_ms);
            self.flush_pending_entry(now_ms, &mut effects);
        }
        effects
    }

    pub fn set_buffering(&mut self, buffering: bool, now_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        if self.self_member.as_ref().is_some_and(|m| m.buffering != buffering) {
            if let Some(m) = &mut self.self_member {
                m.buffering = buffering;
                m.seq += 1;
            }
            self.schedule_entry(SETTLE_MS, now_ms);
            self.refresh_members(now_ms);
            self.flush_pending_entry(now_ms, &mut effects);
        }
        effects
    }

    pub fn set_away(&mut self, away: bool, now_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        if self.self_member.as_ref().is_some_and(|m| m.away != away) {
            if let Some(m) = &mut self.self_member {
                m.away = away;
                if away {
                    m.waiting = false;
                    m.buffering = false;
                }
                m.seq += 1;
            }
            self.schedule_entry(SETTLE_MS, now_ms);
            self.refresh_members(now_ms);
            self.flush_pending_entry(now_ms, &mut effects);
        }
        effects
    }

    pub fn report_position(&self, video_id: &str, position: f64, paused: bool, stalled: bool) -> Vec<RoomEffect> {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return Vec::new();
        };
        if st.knocking {
            return Vec::new();
        }
        vec![RoomEffect::Send(json!({
            "t": "at",
            "from": me.id,
            "videoId": video_id,
            "position": position,
            "paused": paused,
            "lag": self.my_lag(),
            "stalled": stalled
        }))]
    }

    pub fn send_reaction(&mut self, emoji: &str, now_ms: f64) -> (bool, Vec<RoomEffect>) {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return (false, Vec::new());
        };
        if st.knocking || !PARTY_REACTIONS.contains(&emoji) {
            return (false, Vec::new());
        }
        if now_ms - self.last_reaction_at < REACTION_COOLDOWN_MS {
            return (false, Vec::new());
        }
        self.last_reaction_at = now_ms;
        let from = me.id.clone();
        self.push_reaction(&from, emoji, now_ms);
        (true, vec![RoomEffect::Send(json!({ "t": "react", "from": from, "emoji": emoji }))])
    }

    pub fn send_chat(&mut self, raw: &str, msg_id: String, wall_ms: f64) -> (bool, Vec<RoomEffect>) {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return (false, Vec::new());
        };
        if st.knocking {
            return (false, Vec::new());
        }
        let Some(text) = clean_text(raw, 240) else {
            return (false, Vec::new());
        };
        let from = me.id.clone();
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
        let pos = position.filter(|p| p.is_finite());
        let (ok, effects) = self.party_act(ActPatch { position: pos, ..Default::default() }, now_ms, wall_ms);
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
        let mut effects = Vec::new();
        if !self.is_host() {
            return effects;
        }
        let (Some(st), Some(me)) = (&mut self.state, &self.self_member) else {
            return effects;
        };
        let mut next = st.rules.clone();
        next.v += 1;
        if let Some(h) = patch.host {
            next.host = h;
        }
        if let Some(v) = patch.locked {
            next.locked = v;
        }
        if let Some(v) = patch.control {
            next.control = v;
        }
        if let Some(v) = patch.wait {
            next.wait = v;
        }
        if let Some(v) = patch.stall {
            next.stall = v;
        }
        if let Some(v) = patch.approve {
            next.approve = v;
        }
        if let Some(v) = patch.out {
            next.out = v;
        }
        let me_id = me.id.clone();
        self.rules_by = me_id.clone();
        self.last_rules_sent_v = next.v;
        self.next_rules_heartbeat_at = now_ms + RULES_HEARTBEAT_MS;
        st.rules = next.clone();
        self.bump_rev();
        self.say(now_ms, format!("rules v{} by {}", next.v, tag(Some(&me_id))));
        effects.push(RoomEffect::Send(json!({ "t": "rules", "from": me_id, "rules": next })));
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
        if !self.is_host() || self.self_member.as_ref().is_some_and(|m| m.id == id) {
            return Vec::new();
        }
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else {
            return Vec::new();
        };
        let who = self.state.as_ref().and_then(|st| st.members.iter().find(|m| m.id() == id).cloned());
        let mut out: Vec<String> = self
            .state
            .as_ref()
            .map(|st| st.rules.out.iter().filter(|o| o.as_str() != id).cloned().collect())
            .unwrap_or_default();
        out.push(id.to_owned());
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

    pub fn admit(&mut self, id: &str, now_ms: f64) -> Vec<RoomEffect> {
        if !self.is_host() {
            return Vec::new();
        }
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else {
            return Vec::new();
        };
        self.answered.insert(id.to_owned(), AnsweredEntry { at: now_ms, refuse: None });
        self.admitted.insert(id.to_owned());
        self.say(now_ms, format!("let {} in", tag(Some(id))));
        vec![RoomEffect::Send(json!({ "t": "admit", "from": me_id, "to": id }))]
    }

    pub fn deny(&mut self, id: &str, now_ms: f64) -> Vec<RoomEffect> {
        if !self.is_host() {
            return Vec::new();
        }
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else {
            return Vec::new();
        };
        self.answered.insert(id.to_owned(), AnsweredEntry { at: now_ms, refuse: Some(Refusal::Denied) });
        self.say(now_ms, format!("turned {} away", tag(Some(id))));
        self.refresh_members(now_ms);
        vec![RoomEffect::Send(json!({ "t": "refuse", "from": me_id, "to": id, "why": "denied" }))]
    }

    pub fn end_party(&mut self, now_ms: f64) -> Vec<RoomEffect> {
        if !self.is_host() {
            return Vec::new();
        }
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else {
            return Vec::new();
        };
        let mut effects = vec![RoomEffect::Send(json!({ "t": "end", "from": me_id }))];
        effects.extend(self.leave_party(now_ms));
        effects
    }

    pub fn handle_message(&mut self, raw: &Value, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        let Some(msg) = parse_message(raw) else {
            return effects;
        };
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else {
            return effects;
        };
        let Some(st) = &self.state else {
            return effects;
        };
        let from = msg.from().to_owned();
        if st.rules.out.iter().any(|o| o == &from) && from != me_id {
            return effects;
        }
        if from != me_id {
            if self.left.contains(&from) {
                return effects;
            }
            self.room_seen = true;
            let was_ghost = self.ghosts.remove(&from);
            if was_ghost {
                self.say(now_ms, format!("{} heard from again", tag(Some(&from))));
            }
            let was_lost = self.is_lost(&from, now_ms) || was_ghost;
            self.heard.insert(from.clone(), now_ms);
            if was_lost {
                self.refresh_members(now_ms);
            }
        } else {
            self.unanswered = 0;
        }

        match msg {
            PartyMessage::Ping { from, sent, seq } => {
                if from == me_id {
                    if let Some(rtt) = round_trip(sent, now_ms) {
                        if self.rtts.len() >= 5 {
                            self.rtts.pop_front();
                        }
                        self.rtts.push_back(rtt);
                    }
                } else if let Some(s) = seq {
                    self.pinged.insert(from.clone(), s);
                    self.ask_if_stale(&from, now_ms, &mut effects);
                }
            }
            PartyMessage::Presence { from, to } => {
                if to == me_id && from != me_id {
                    self.renew(&format!("{} asked", tag(Some(&from))), now_ms, &mut effects);
                }
            }
            PartyMessage::Hello { from } => {
                if from != me_id && self.state.as_ref().is_some_and(|s| !s.knocking) {
                    self.send_rules(&mut effects);
                    self.send_timeline(None, now_ms, &mut effects);
                }
            }
            PartyMessage::Bye { from } => {
                if from == me_id {
                    return effects;
                }
                let who = self.state.as_ref().and_then(|s| s.members.iter().find(|m| m.id() == from).cloned());
                self.left.insert(from.clone());
                self.known.remove(&from);
                self.heard.remove(&from);
                self.pinged.remove(&from);
                self.listed.retain(|m| m.id() != from);
                self.missing.remove(&from);
                if let Some(w) = who {
                    if self.state.as_ref().is_some_and(|s| !s.quiet) {
                        self.push_note(Some(w), "left", false, now_ms);
                    }
                }
                self.refresh_members(now_ms);
            }
            PartyMessage::Rules { from, rules } => {
                let Some(st) = &self.state else {
                    return effects;
                };
                let cur = st.rules.clone();
                let from_host = st.host_id.as_deref() == Some(from.as_str())
                    || rules.host.as_deref() == Some(from.as_str())
                    || cur.v == 0;
                let handed_over =
                    st.host_id.as_deref() == Some(from.as_str()) && from != self.rules_by && self.presence_seen;
                if !handed_over && (rules.v < cur.v || (rules.v == cur.v && from <= self.rules_by)) {
                    return effects;
                }
                if !from_host || (self.presence_seen && !self.in_room(&from) && from != me_id) {
                    return effects;
                }
                if rules.out.iter().any(|o| o == &me_id) {
                    self.exit_with(KICKED, now_ms, &mut effects);
                    return effects;
                }
                let removed: Vec<Member> = st
                    .members
                    .iter()
                    .filter(|m| rules.out.iter().any(|o| o == m.id()) && !cur.out.iter().any(|o| o == m.id()))
                    .cloned()
                    .collect();
                self.rules_by = from;
                if let Some(st) = &mut self.state {
                    st.rules = rules.clone();
                    if st.knocking && rules.approve {
                        self.join_timeout_at = None;
                    }
                }
                self.bump_rev();
                for m in removed {
                    self.push_note(Some(m), "was removed by the host", false, now_ms);
                }
                self.refresh_members(now_ms);
                self.host_duty(now_ms, wall_ms, &mut effects);
            }
            PartyMessage::Admit { from, to } => {
                let host_id = self.state.as_ref().and_then(|s| s.host_id.clone());
                if from != me_id
                    && host_id.as_deref() == Some(from.as_str())
                    && to != me_id
                    && self.admitted.insert(to.clone())
                {
                    self.refresh_members(now_ms);
                }
                if to != me_id || !self.in_room(&from) || from == me_id {
                    return effects;
                }
                if self.state.as_ref().is_some_and(|s| !s.knocking) {
                    self.renew("the host still has me knocking", now_ms, &mut effects);
                }
                self.let_in(now_ms, &mut effects);
            }
            PartyMessage::Refuse { from, to, why } => {
                if to == me_id
                    && self.state.as_ref().is_some_and(|s| s.knocking)
                    && self.in_room(&from)
                    && from != me_id
                {
                    let msg = match why {
                        Refusal::Locked => "This watch party is locked. Ask the host to unlock it.",
                        Refusal::Denied => "The host didn't let you in.",
                    };
                    self.fail_join(msg, now_ms, &mut effects);
                }
            }
            PartyMessage::Kick { from, to } => {
                if to == me_id
                    && self.state.as_ref().and_then(|s| s.host_id.as_deref()) == Some(from.as_str())
                    && from != me_id
                {
                    self.exit_with(KICKED, now_ms, &mut effects);
                }
            }
            PartyMessage::End { from } => {
                if self.state.as_ref().and_then(|s| s.host_id.as_deref()) == Some(from.as_str()) && from != me_id {
                    self.exit_with(ENDED, now_ms, &mut effects);
                }
            }
            PartyMessage::At { from, video_id, position, paused, lag, stalled } => {
                if !self.in_room(&from) {
                    return effects;
                }
                let at_ms = now_ms - (lag + self.my_lag()) * 1000.0;
                let was = self.state.as_ref().and_then(|s| s.positions.get(&from)).and_then(|p| p.stalled);
                if let Some(st) = &mut self.state {
                    st.positions.insert(from, MemberPosition { video_id, position, paused, stalled, at_ms });
                }
                self.bump_rev();
                if stalled != was {
                    self.host_duty(now_ms, wall_ms, &mut effects);
                }
            }
            PartyMessage::React { from, emoji } => {
                if from != me_id && self.in_room(&from) {
                    self.push_reaction(&from, &emoji, now_ms);
                }
            }
            PartyMessage::Chat { from, id, text } => {
                if from != me_id && self.in_room(&from) {
                    self.push_chat(id, &from, text, wall_ms);
                }
            }
            PartyMessage::State { from, tl, no } => {
                if from == me_id {
                    return effects;
                }
                let relay = tl.by != from;
                if relay && !self.presence_seen {
                    self.early_relay = Some(raw.clone());
                    return effects;
                }
                let cur = self.state.as_ref().and_then(|s| s.playback.clone());
                let host_id = self.state.as_ref().and_then(|s| s.host_id.clone());
                let refused = no.as_ref().is_some_and(|n| {
                    cur.as_ref().is_some_and(|c| {
                        host_id.as_deref() == Some(from.as_str()) && n.v == c.timeline.v && n.by == c.timeline.by
                    })
                });
                if refused {
                    if let Some(c) = &cur {
                        if c.timeline.by == me_id {
                            self.refused_v = self.refused_v.max(c.timeline.v);
                        }
                    }
                }
                let member_ids: Option<Vec<String>> = if self.presence_seen {
                    self.state.as_ref().map(|s| s.members.iter().map(|m| m.id().to_owned()).collect())
                } else {
                    None
                };
                let cur_ref = cur.as_ref().map(|c| TimelineRef { v: c.timeline.v, by: c.timeline.by.clone() });
                let host_only = self.state.as_ref().is_some_and(|s| s.rules.control == RoomControl::Host);
                let takes = refused
                    || if relay {
                        self.relay_takes(&from, cur.as_ref(), &tl)
                    } else {
                        takes_over(cur_ref.as_ref(), &tl, member_ids.as_deref(), host_id.as_deref(), host_only)
                    };
                if !takes {
                    let ahead = cur
                        .as_ref()
                        .is_some_and(|c| c.timeline.v > tl.v || (c.timeline.v == tl.v && c.timeline.by > tl.by));
                    let knocking = self.state.as_ref().is_some_and(|s| s.knocking);
                    if ahead && !knocking && now_ms - self.last_answer >= ANSWER_MS {
                        self.last_answer = now_ms;
                        self.send_timeline(None, now_ms, &mut effects);
                    } else if !ahead
                        && cur.is_some()
                        && self.is_host()
                        && !relay
                        && now_ms - self.last_answer >= ANSWER_MS
                    {
                        self.last_answer = now_ms;
                        self.send_timeline(Some(TimelineRef { v: tl.v, by: tl.by }), now_ms, &mut effects);
                    }
                    return effects;
                }
                let next = Playback { at_ms: now_ms - (tl.lag + self.my_lag()) * 1000.0, timeline: tl.clone() };
                if let Some(c) = &cur {
                    if tl.v != c.timeline.v || tl.by != c.timeline.by {
                        self.describe_change(c, &next, now_ms);
                    }
                }
                if let Some(st) = &mut self.state {
                    st.playback = Some(next);
                }
                self.paused_hb_sent_v = None;
                self.bump_rev();
                if self.state.as_ref().is_some_and(|s| s.knocking && s.rules.v == 0) {
                    self.let_in(now_ms, &mut effects);
                }
                self.check_joined(&mut effects);
                self.host_duty(now_ms, wall_ms, &mut effects);
            }
        }
        effects
    }

    pub fn handle_presence(&mut self, list: Vec<PartyPresence>, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else {
            return effects;
        };
        if self.state.is_none() {
            return effects;
        }
        let filtered: Vec<Member> =
            list.into_iter().filter(|m| !self.left.contains(&m.id)).map(Member::from_presence).collect();
        if filtered.iter().any(|m| m.id() != me_id) {
            self.room_seen = true;
        }
        if self.place_in_line {
            self.place_in_line = false;
            let last =
                filtered.iter().filter(|m| m.id() != me_id).map(|m| m.presence.joined_at).fold(0.0_f64, f64::max);
            if let Some(me) = &mut self.self_member {
                if me.joined_at <= last {
                    me.joined_at = last + 1.0;
                    me.seq += 1;
                    self.schedule_entry(SETTLE_MS, now_ms);
                }
            }
        }
        for m in &filtered {
            self.known.insert(m.id().to_owned(), m.clone());
            if m.id() != me_id && !self.heard.contains_key(m.id()) {
                self.heard.insert(m.id().to_owned(), now_ms);
            }
        }
        let before: HashMap<String, Member> = self.listed.iter().map(|m| (m.id().to_owned(), m.clone())).collect();
        let after: HashSet<String> = filtered.iter().map(|m| m.id().to_owned()).collect();
        let out = self.state.as_ref().map(|s| s.rules.out.clone()).unwrap_or_default();
        if self.presence_seen {
            let quiet = self.state.as_ref().is_some_and(|s| s.quiet);
            if !quiet {
                for m in &filtered {
                    let was_in = before.get(m.id()).is_some_and(|b| !b.presence.knock);
                    if !m.presence.knock
                        && !was_in
                        && !self.missing.contains_key(m.id())
                        && m.id() != me_id
                        && !out.iter().any(|o| o == m.id())
                    {
                        self.push_note(Some(m.clone()), "joined", false, now_ms);
                    }
                }
            }
            for m in &self.listed {
                if !after.contains(m.id()) && !m.presence.knock && m.id() != me_id && !self.missing.contains_key(m.id())
                {
                    self.missing.insert(m.id().to_owned(), MissingEntry { member: m.clone(), since: now_ms });
                }
            }
        }
        for id in &after {
            self.missing.remove(id);
        }
        self.presence_seen = true;
        self.listed = filtered;
        self.refresh_members(now_ms);
        if let Some(raw) = self.early_relay.take() {
            effects.extend(self.handle_message(&raw, now_ms, wall_ms));
        }
        self.host_duty(now_ms, wall_ms, &mut effects);
        self.flush_pending_entry(now_ms, &mut effects);
        effects
    }

    /// Advances periodic timers (ping, heartbeat, duty, entry settle, join timeout, expirations).
    pub fn tick(&mut self, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        if self.state.is_none() || self.self_member.is_none() {
            return effects;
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

        if let Some(at) = self.join_timeout_at {
            if now_ms >= at {
                self.join_timeout_at = None;
                self.join_timed_out(now_ms, &mut effects);
                if self.state.is_none() {
                    return effects;
                }
            }
        }

        if now_ms >= self.next_ping_at {
            let steady = self.rtts.len() >= 3
                && self.missing.is_empty()
                && self.stale_since.is_none()
                && self.state.as_ref().is_some_and(|s| s.status == PartyStatus::Live);
            let step = if steady { STEADY_PING_MS } else { PING_MS };
            while self.next_ping_at <= now_ms {
                self.next_ping_at += step;
            }
            self.send_ping(now_ms, &mut effects);
        }

        if now_ms >= self.next_heartbeat_at {
            let paused_v = self
                .state
                .as_ref()
                .and_then(|s| s.playback.as_ref())
                .filter(|p| p.timeline.paused)
                .map(|p| p.timeline.v);
            let step = if paused_v.is_some() && paused_v == self.paused_hb_sent_v {
                PAUSED_HEARTBEAT_MS
            } else {
                HEARTBEAT_MS
            };
            while self.next_heartbeat_at <= now_ms {
                self.next_heartbeat_at += step;
            }
            if self.is_host() {
                let rules_v = self.state.as_ref().map_or(0, |s| s.rules.v);
                if rules_v > 0 && (rules_v != self.last_rules_sent_v || now_ms >= self.next_rules_heartbeat_at) {
                    self.last_rules_sent_v = rules_v;
                    self.next_rules_heartbeat_at = now_ms + RULES_HEARTBEAT_MS;
                    self.send_rules(&mut effects);
                }
                self.send_timeline(None, now_ms, &mut effects);
                self.paused_hb_sent_v = paused_v;
            }
        }

        if now_ms >= self.next_duty_at {
            while self.next_duty_at <= now_ms {
                self.next_duty_at += DUTY_MS;
            }
            self.duty(now_ms, wall_ms, &mut effects);
        }

        effects
    }

    fn entry_free(&mut self, now_ms: f64) -> f64 {
        self.entry_sent.retain(|t| now_ms - *t < PRESENCE_WINDOW_MS);
        if self.entry_sent.len() < PRESENCE_MAX {
            now_ms
        } else {
            self.entry_sent[self.entry_sent.len() - PRESENCE_MAX] + PRESENCE_WINDOW_MS
        }
    }

    fn schedule_entry(&mut self, wait_ms: f64, now_ms: f64) {
        if self.pending_entry_at.is_some() {
            return;
        }
        let at = (now_ms + wait_ms).max(self.entry_free(now_ms));
        self.pending_entry_at = Some(at);
    }

    fn flush_pending_entry(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let Some(at) = self.pending_entry_at else {
            return;
        };
        if now_ms < at {
            return;
        }
        self.pending_entry_at = None;
        if self.state.as_ref().is_none_or(|s| s.status != PartyStatus::Live) {
            return;
        }
        let Some(me) = self.self_member.clone() else {
            return;
        };
        self.entry_sent.push(now_ms);
        self.unconfirmed += 1;
        if self.stale_since.is_some() {
            self.stale_since = Some(now_ms);
        }
        self.sent_seq = me.seq;
        effects.push(RoomEffect::Track(me));
    }

    fn reopen(&mut self, why: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        self.say(now_ms, why);
        self.unanswered = 0;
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
        effects.push(RoomEffect::Reconnect);
    }

    fn join_timed_out(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if self.state.as_ref().is_some_and(|s| !s.knocking && s.playback.is_some()) {
            return;
        }
        let someone = self.room_seen;
        if someone && now_ms - self.join_started < JOIN_GIVE_UP_MS {
            self.join_timeout_at = Some(now_ms + JOIN_TIMEOUT_MS);
            return;
        }
        let live = self.state.as_ref().is_some_and(|s| s.status == PartyStatus::Live);
        let msg = if someone || !live { UNREACHABLE } else { "There's no watch party with that code." };
        self.fail_join(msg, now_ms, effects);
    }

    fn fail_join(&mut self, msg: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if !self.pending_join {
            return;
        }
        self.say(now_ms, format!("join failed: {msg}"));
        self.pending_join = false;
        effects.extend(self.leave_party(now_ms));
        effects.push(RoomEffect::JoinFailed(msg.to_owned()));
    }

    fn check_joined(&mut self, effects: &mut Vec<RoomEffect>) {
        if !self.pending_join {
            return;
        }
        if self.state.as_ref().is_some_and(|s| !s.knocking && s.playback.is_some()) {
            self.pending_join = false;
            effects.push(RoomEffect::Joined);
        }
    }

    fn let_in(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if self.state.as_ref().is_none_or(|s| !s.knocking) {
            return;
        }
        self.join_timeout_at = None;
        self.say(now_ms, "let in");
        if let Some(st) = &mut self.state {
            st.knocking = false;
        }
        self.bump_rev();
        if let Some(m) = &mut self.self_member {
            m.knock = false;
            m.seq += 1;
        }
        self.schedule_entry(SETTLE_MS, now_ms);
        self.refresh_members(now_ms);
        self.check_joined(effects);
    }

    fn send_hello(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else {
            return;
        };
        self.last_hello = now_ms;
        effects.push(RoomEffect::Send(json!({ "t": "hello", "from": me_id })));
    }

    fn send_ping(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return;
        };
        if st.status == PartyStatus::Live && self.unanswered >= ECHO_MISSES {
            let n = self.unanswered;
            self.reopen(&format!("my last {n} pings haven't come back: reconnecting"), now_ms, effects);
            return;
        }
        effects.push(RoomEffect::Send(json!({
            "t": "ping",
            "from": me.id,
            "sent": now_ms,
            "seq": self.sent_seq
        })));
        self.unanswered += 1;
    }

    fn send_rules(&self, effects: &mut Vec<RoomEffect>) {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return;
        };
        if st.rules.v > 0 {
            effects.push(RoomEffect::Send(json!({ "t": "rules", "from": me.id, "rules": st.rules })));
        }
    }

    fn send_timeline(&self, no: Option<TimelineRef>, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return;
        };
        let Some(p) = &st.playback else {
            return;
        };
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
        if self.self_member.is_none() || now_ms - self.last_renew < HEAL_MS {
            return;
        }
        self.last_renew = now_ms;
        self.say(now_ms, format!("sending my entry again: {why}"));
        self.schedule_entry(0.0, now_ms);
        self.flush_pending_entry(now_ms, effects);
    }

    fn ask_for_entry(&mut self, id: &str, why: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else {
            return;
        };
        let prev = self.asked.get(id).copied().unwrap_or(f64::NEG_INFINITY);
        if now_ms - prev < HEAL_MS {
            return;
        }
        self.asked.insert(id.to_owned(), now_ms);
        self.say(now_ms, format!("asked {} for its entry: {why}", tag(Some(id))));
        effects.push(RoomEffect::Send(json!({ "t": "presence", "from": me_id, "to": id })));
    }

    fn ask_if_stale(&mut self, id: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        let entry_seq = self.listed.iter().find(|m| m.id() == id).map(|m| m.presence.seq);
        let theirs = self.pinged.get(id).copied().unwrap_or(0);
        if let Some(es) = entry_seq {
            if es < theirs {
                self.ask_for_entry(id, &format!("stale #{es} < #{theirs}"), now_ms, effects);
            }
        }
    }

    fn is_lost(&self, id: &str, now_ms: f64) -> bool {
        let quiet = now_ms - self.heard.get(id).copied().unwrap_or(f64::NEG_INFINITY);
        if self.missing.contains_key(id) {
            quiet >= LIVE_MS
        } else {
            quiet >= GHOST_MS
        }
    }

    fn relay_takes(&self, from: &str, cur: Option<&Playback>, tl: &Timeline) -> bool {
        let Some(st) = &self.state else {
            return false;
        };
        if !self.in_room(from) {
            return false;
        }
        let host = st.host_id.as_deref() == Some(from);
        if !host && (st.rules.control != RoomControl::Everyone || self.in_room(&tl.by)) {
            return false;
        }
        let Some(c) = cur else {
            return true;
        };
        if tl.v < c.timeline.v || (tl.v == c.timeline.v && tl.by < c.timeline.by) {
            return false;
        }
        host || tl.v - c.timeline.v <= V_JUMP_MAX
    }

    fn talking_unlisted(&self, now_ms: f64) -> Vec<String> {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return Vec::new();
        };
        self.heard
            .iter()
            .filter(|(id, at)| {
                now_ms - **at < LIVE_MS
                    && id.as_str() != me.id
                    && self.known.contains_key(*id)
                    && !self.missing.contains_key(*id)
                    && !self.listed.iter().any(|m| m.id() == id.as_str())
                    && !st.rules.out.iter().any(|o| o == *id)
                    && self.known.get(*id).is_some_and(|k| !k.presence.knock || self.admitted.contains(*id))
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn refresh_members(&mut self, now_ms: f64) {
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return;
        };
        let mine = self.listed.iter().find(|m| m.id() == me.id);
        let up_to_date = mine.is_some_and(|m| m.presence.seq >= me.seq);
        if !self.presence_seen || up_to_date {
            self.stale_since = None;
        } else if self.stale_since.is_none() {
            self.stale_since = Some(now_ms);
        }
        if self.presence_seen && up_to_date {
            self.unconfirmed = 0;
        }
        let out = st.rules.out.clone();
        let mut others: Vec<Member> = self
            .listed
            .iter()
            .filter(|m| {
                m.id() != me.id
                    && !self.missing.contains_key(m.id())
                    && !self.ghosts.contains(m.id())
                    && !out.iter().any(|o| o == m.id())
            })
            .cloned()
            .map(|mut m| {
                if m.presence.knock && self.admitted.contains(m.id()) {
                    m.presence.knock = false;
                }
                if self.is_lost(m.id(), now_ms) {
                    m.lost = true;
                }
                m
            })
            .collect();
        let knockers: Vec<Member> = others
            .iter()
            .filter(|m| m.presence.knock && self.answered.get(m.id()).and_then(|a| a.refuse).is_none())
            .cloned()
            .collect();
        others.retain(|m| !m.presence.knock);

        let lost: Vec<Member> = self
            .missing
            .values()
            .filter(|x| !out.iter().any(|o| o == x.member.id()))
            .map(|x| {
                let mut m = x.member.clone();
                if self.is_lost(m.id(), now_ms) {
                    m.lost = true;
                    m.reconnecting = false;
                } else {
                    m.lost = false;
                    m.reconnecting = true;
                }
                m
            })
            .collect();

        let unlisted: Vec<Member> = self
            .talking_unlisted(now_ms)
            .into_iter()
            .filter_map(|id| {
                let mut m = self.known.get(&id)?.clone();
                m.presence.knock = false;
                m.reconnecting = true;
                m.lost = false;
                Some(m)
            })
            .collect();

        let mut members = Vec::new();
        members.extend(others);
        members.extend(lost);
        members.extend(unlisted);
        members.push(Member::from_presence(me.clone()));
        members.sort_by(|a, b| a.presence.joined_at.total_cmp(&b.presence.joined_at).then_with(|| a.id().cmp(b.id())));

        let present: Vec<&Member> = members.iter().filter(|m| !m.lost && !m.presence.knock).collect();
        let named = st.rules.host.as_deref().and_then(|h| present.iter().find(|m| m.id() == h).copied());
        let host_id = named.or_else(|| present.first().copied()).map(|m| m.id().to_owned());
        let before = st.host_id.clone();

        let mut changed = false;
        if let Some(st) = &mut self.state {
            if st.members != members || st.knockers != knockers || st.host_id != host_id {
                st.members = members.clone();
                st.knockers = knockers;
                st.host_id = host_id.clone();
                changed = true;
            }
        }
        if changed {
            self.bump_rev();
        }
        if self.presence_seen && before.is_some() && host_id.is_some() && before != host_id {
            let who = host_id.as_deref().and_then(|h| members.iter().find(|m| m.id() == h).cloned());
            self.push_note(who, "is now the host", false, now_ms);
        }
    }

    fn duty(&mut self, now_ms: f64, wall_ms: f64, effects: &mut Vec<RoomEffect>) {
        let Some(st) = &self.state else {
            return;
        };
        let Some(me_id) = self.self_member.as_ref().map(|m| m.id.clone()) else {
            return;
        };
        if st.playback.is_none() && st.status == PartyStatus::Live && now_ms - self.last_hello >= HEAL_MS {
            self.send_hello(now_ms, effects);
        }
        if let Some(stale) = self.stale_since {
            if now_ms - stale >= HEAL_MS
                && self.pending_entry_at.is_none()
                && self.state.as_ref().is_some_and(|s| s.status == PartyStatus::Live)
            {
                self.stale_since = Some(now_ms);
                if self.unconfirmed >= 2 {
                    self.reopen("presence entry stayed stale: reconnecting", now_ms, effects);
                } else {
                    self.schedule_entry(0.0, now_ms);
                    self.flush_pending_entry(now_ms, effects);
                }
            }
        }

        let mut gone = false;
        let out = self.state.as_ref().map(|s| s.rules.out.clone()).unwrap_or_default();
        let quiet = self.state.as_ref().is_some_and(|s| s.quiet);

        if !self.missing.is_empty() {
            let missing_ids: Vec<String> = self.missing.keys().cloned().collect();
            for id in missing_ids {
                let since = self.missing[&id].since;
                let last_heard = self.heard.get(&id).copied().unwrap_or(f64::NEG_INFINITY);
                let deadline = since.max(last_heard + LIVE_MS);
                if !self.is_lost(&id, now_ms) || now_ms - deadline < GONE_MS {
                    continue;
                }
                if let Some(entry) = self.missing.remove(&id) {
                    self.heard.remove(&id);
                    if !quiet && !out.iter().any(|o| o == &id) {
                        self.push_note(Some(entry.member), "left", false, now_ms);
                    }
                    gone = true;
                }
            }
        }

        if self.state.as_ref().is_some_and(|s| s.status == PartyStatus::Live) && !self.listed.is_empty() {
            let mut newly_ghosted: Vec<Member> = Vec::new();
            for m in &self.listed {
                if m.id() == me_id || self.missing.contains_key(m.id()) || self.ghosts.contains(m.id()) {
                    continue;
                }
                let last_heard = self.heard.get(m.id()).copied().unwrap_or(now_ms);
                if now_ms - last_heard < GHOST_MS + GONE_MS {
                    continue;
                }
                newly_ghosted.push(m.clone());
            }
            for m in newly_ghosted {
                self.ghosts.insert(m.id().to_owned());
                if !quiet && !m.presence.knock && !out.iter().any(|o| o == m.id()) {
                    self.push_note(Some(m), "left", false, now_ms);
                }
                gone = true;
            }
        }

        if !self.pinged.is_empty() {
            let pinged_ids: Vec<String> = self.pinged.keys().cloned().collect();
            for id in pinged_ids {
                self.ask_if_stale(&id, now_ms, effects);
            }
        }
        if !self.heard.is_empty() {
            let need_ask: Vec<String> = self
                .heard
                .iter()
                .filter(|(id, at)| {
                    now_ms - **at < LIVE_MS
                        && *id != &me_id
                        && !out.iter().any(|o| o == *id)
                        && (!self.listed.iter().any(|m| m.id() == id.as_str()) || self.missing.contains_key(*id))
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in need_ask {
                self.ask_for_entry(&id, "talking, missing from presence", now_ms, effects);
            }
        }

        let changed = self.state.as_ref().is_some_and(|st| {
            let mut shown_lost: Vec<&str> = st.members.iter().filter(|m| m.lost).map(|m| m.id()).collect();
            let mut now_lost: Vec<&str> =
                st.members.iter().filter(|m| m.id() != me_id && self.is_lost(m.id(), now_ms)).map(|m| m.id()).collect();
            shown_lost.sort_unstable();
            now_lost.sort_unstable();
            if shown_lost != now_lost {
                return true;
            }
            let mut shown_unlisted: Vec<String> = st
                .members
                .iter()
                .filter(|m| m.reconnecting && !self.missing.contains_key(m.id()))
                .map(|m| m.id().to_owned())
                .collect();
            let mut cur_unlisted = self.talking_unlisted(now_ms);
            shown_unlisted.sort();
            cur_unlisted.sort();
            shown_unlisted != cur_unlisted
        });
        if gone || changed {
            self.refresh_members(now_ms);
        }
        self.host_duty(now_ms, wall_ms, effects);
    }

    fn host_duty(&mut self, now_ms: f64, wall_ms: f64, effects: &mut Vec<RoomEffect>) {
        if !self.is_host() {
            return;
        }
        let (Some(st), Some(me)) = (&self.state, &self.self_member) else {
            return;
        };
        let Some(p) = st.playback.clone() else {
            return;
        };
        if st.rules.host.as_deref().is_some_and(|h| h != me.id) {
            let me_id = me.id.clone();
            effects.extend(self.set_rules(
                RulesPatch { host: Some(Some(me_id)), ..Default::default() },
                now_ms,
                wall_ms,
            ));
            return;
        }
        if st.rules.v == 0 {
            effects.extend(self.set_rules(RulesPatch::default(), now_ms, wall_ms));
            return;
        }

        let out = st.rules.out.clone();
        let locked = st.rules.locked;
        let approve = st.rules.approve;
        let me_id = me.id.clone();
        let knocking: Vec<Member> = self
            .listed
            .iter()
            .filter(|m| {
                m.presence.knock
                    && !out.iter().any(|o| o == m.id())
                    && self.answered.get(m.id()).and_then(|a| a.refuse) != Some(Refusal::Denied)
            })
            .cloned()
            .collect();
        for k in knocking {
            let prev = self.answered.get(k.id()).cloned();
            if prev.as_ref().is_some_and(|a| now_ms - a.at < DUTY_MS) {
                continue;
            }
            if locked {
                self.answered.insert(k.id().to_owned(), AnsweredEntry { at: now_ms, refuse: Some(Refusal::Locked) });
                effects.push(RoomEffect::Send(json!({
                    "t": "refuse",
                    "from": me_id,
                    "to": k.id(),
                    "why": "locked"
                })));
            } else if prev.is_some() || !approve {
                effects.extend(self.admit(k.id(), now_ms));
            }
        }

        let members = self.state.as_ref().map(|s| s.members.clone()).unwrap_or_default();
        let wait_rule = self.state.as_ref().is_some_and(|s| s.rules.wait);
        for m in &members {
            if wait_rule && m.presence.waiting && !m.presence.away && !m.lost {
                self.waiting_since.entry(m.id().to_owned()).or_insert(wall_ms);
            } else {
                self.waiting_since.remove(m.id());
            }
        }
        self.waiting_since.retain(|id, _| members.iter().any(|m| m.id() == id));
        let loading =
            members.iter().any(|m| self.waiting_since.get(m.id()).is_some_and(|s| wall_ms - *s < HOLD_MAX_MS));

        let stall_rule = self.state.as_ref().is_some_and(|s| s.rules.stall && !p.timeline.paused);
        let stalled = self.stalls_held(&members, stall_rule, now_ms);
        let hold = loading || !stalled.is_empty();
        if hold == p.timeline.held {
            return;
        }
        let patch = if hold && !loading {
            ActPatch {
                held: Some(true),
                position: Some(self.stall_position(&stalled, &p, now_ms)),
                ..Default::default()
            }
        } else {
            ActPatch { held: Some(hold), ..Default::default() }
        };
        let (_, act_fx) = self.party_act(patch, now_ms, wall_ms);
        effects.extend(act_fx);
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
        self.stall_since.retain(|id, _| stalling.iter().any(|m| m.id() == id));
        self.stall_holds.retain(|_, holds| {
            holds.retain(|t| now_ms - *t < STALL_WINDOW_MS);
            !holds.is_empty()
        });
        let mut out = Vec::new();
        for m in stalling {
            let Some(&since) = self.stall_since.get(m.id()) else {
                self.stall_since.insert(m.id().to_owned(), now_ms);
                continue;
            };
            if now_ms - since < STALL_SETTLE_MS || now_ms - since >= STALL_HOLD_MAX_MS {
                continue;
            }
            let holds = self.stall_holds.entry(m.id().to_owned()).or_default();
            if holds.contains(&since) {
                out.push(m);
            } else if holds.len() < STALL_HOLDS_MAX {
                holds.push(since);
                out.push(m);
            }
        }
        out
    }

    fn is_stalled(&self, m: &Member, now_ms: f64) -> bool {
        if let Some(at) = self.state.as_ref().and_then(|s| s.positions.get(m.id())) {
            if let Some(stalled) = at.stalled {
                if now_ms - at.at_ms < LIVE_MS {
                    return stalled;
                }
            }
        }
        m.presence.buffering
    }

    fn stall_position(&self, stalled: &[Member], p: &Playback, now_ms: f64) -> f64 {
        let room = p.expected_position(now_ms);
        let mut best: Option<f64> = None;
        if let Some(st) = &self.state {
            for m in stalled {
                if let Some(at) = st.positions.get(m.id()) {
                    if at.video_id == p.timeline.media.video_id
                        && at.paused
                        && room - at.position > 0.0
                        && room - at.position <= STALL_REWIND_MAX
                    {
                        best = Some(best.map_or(at.position, |b| b.min(at.position)));
                    }
                }
            }
        }
        best.unwrap_or(room)
    }

    fn describe_change(&mut self, prev: &Playback, next: &Playback, now_ms: f64) {
        if next.timeline.held != prev.timeline.held {
            return;
        }
        let who = self.state.as_ref().and_then(|s| s.members.iter().find(|m| m.id() == next.timeline.by).cloned());
        if prev.timeline.media.video_id != next.timeline.media.video_id {
            let txt = next
                .timeline
                .media
                .label
                .as_ref()
                .map(|l| format!("put on {l}"))
                .unwrap_or_else(|| "changed what's playing".into());
            self.push_note(who, &txt, false, now_ms);
            return;
        }
        if prev.timeline.media != next.timeline.media {
            return;
        }
        if prev.timeline.paused != next.timeline.paused {
            self.push_note(who, if next.timeline.paused { "paused" } else { "resumed" }, false, now_ms);
            return;
        }
        if (next.timeline.position - prev.expected_position(now_ms)).abs() > 3.0 {
            self.push_note(who, &format!("jumped to {}", format_time(next.timeline.position)), false, now_ms);
        }
    }

    fn push_note(&mut self, who: Option<Member>, text: &str, system: bool, now_ms: f64) {
        self.note_id += 1;
        let id = self.note_id;
        if let Some(st) = &mut self.state {
            if st.notes.len() >= 3 {
                st.notes.remove(0);
            }
            st.notes.push(PartyNote { id, who, text: text.to_owned(), system, expires_at: now_ms + NOTE_MS });
            self.bump_rev();
        }
    }

    fn push_reaction(&mut self, from: &str, emoji: &str, now_ms: f64) {
        self.reaction_id += 1;
        let id = self.reaction_id;
        let who = self
            .state
            .as_ref()
            .and_then(|s| s.members.iter().find(|m| m.id() == from).cloned())
            .or_else(|| self.self_member.as_ref().filter(|m| m.id == from).cloned().map(Member::from_presence));
        if let Some(st) = &mut self.state {
            if st.reactions.len() >= REACTION_MAX {
                st.reactions.remove(0);
            }
            st.reactions.push(PartyReaction {
                id,
                from: from.to_owned(),
                who,
                emoji: emoji.to_owned(),
                expires_at: now_ms + REACTION_MS,
            });
            self.bump_rev();
        }
    }

    fn push_chat(&mut self, id: String, from: &str, text: String, wall_ms: f64) {
        if self.state.as_ref().is_some_and(|s| s.chat.iter().any(|c| c.id == id)) {
            return;
        }
        let who = self
            .state
            .as_ref()
            .and_then(|s| s.members.iter().find(|m| m.id() == from).cloned())
            .or_else(|| self.self_member.as_ref().filter(|m| m.id == from).cloned().map(Member::from_presence));
        if let Some(st) = &mut self.state {
            if st.chat.len() >= CHAT_MAX {
                st.chat.remove(0);
            }
            st.chat.push(PartyChatMessage { id, from: from.to_owned(), who, text, at_wall_ms: wall_ms });
            self.bump_rev();
        }
    }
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
