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

#[derive(Default)]
struct RoomRuntime {
    rtts: Vec<f64>,
    place_in_line: bool,
    waiting_since: HashMap<String, f64>,
    stall_since: HashMap<String, f64>,
    stall_holds: HashMap<String, Vec<f64>>,
    join_timeout_at: Option<f64>,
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
    refused_v: u64,
    admitted: HashSet<String>,
    known: HashMap<String, Member>,
    next_ping_at: Option<f64>,
    next_heartbeat_at: Option<f64>,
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
        let at = st.positions.get(member_id).filter(|a| a.video_id == p.timeline.media.video_id)?;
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
        self.rt.rtts.iter().copied().reduce(f64::min).map_or(0.08, |m| m / 2000.0)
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
        self.rt.sent_seq = 0;
        self.logs.clear();
        self.log_start_ms = now_ms;
        self.say(now_ms, log_line);
        self.state = Some(PartyState {
            code,
            status: PartyStatus::Connecting,
            error: None,
            me: me_id.clone(),
            host_id: (!knocking).then_some(me_id),
            members: vec![Member::from_presence(me)],
            playback,
            notes: Vec::new(),
            reactions: Vec::new(),
            chat: Vec::new(),
            rules: RoomRules { v: u64::from(!knocking), ..RoomRules::default() },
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
            }
            ConnectionEvent::Joined => {
                self.say(now_ms, "connection: joined");
                self.rt.unanswered = 0;
                self.rt.unconfirmed = 0;
                self.schedule_entry(0.0, now_ms);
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
        let next = Timeline {
            v: cur.timeline.v.max(self.rt.refused_v) + 1,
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
        self.rt.paused_hb_sent_v = None;
        self.bump_rev();
        self.say(now_ms, format!("sent {}", describe_timeline(&next)));
        effects.push(RoomEffect::Send(json!({ "t": "state", "from": me_id, "tl": next })));
        self.host_duty(now_ms, wall_ms, &mut effects);
        (true, effects)
    }

    fn set_presence(&mut self, now_ms: f64, update: impl FnOnce(&mut PartyPresence) -> bool) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        if self.self_member.as_mut().is_some_and(update) {
            if let Some(m) = &mut self.self_member {
                m.seq += 1;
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

    pub fn report_position(&self, video_id: &str, position: f64, paused: bool, stalled: bool) -> Vec<RoomEffect> {
        let Some(me_id) = self.active_me_id() else { return Vec::new() };
        vec![RoomEffect::Send(json!({
            "t": "at", "from": me_id, "videoId": video_id, "position": position,
            "paused": paused, "lag": self.my_lag(), "stalled": stalled
        }))]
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
        let Some(me_id) = self.host_me_id() else { return Vec::new() };
        self.rt.answered.insert(id.to_owned(), AnsweredEntry { at: now_ms, refuse: None });
        self.rt.admitted.insert(id.to_owned());
        self.say(now_ms, format!("let {} in", tag(Some(id))));
        vec![RoomEffect::Send(json!({ "t": "admit", "from": me_id, "to": id }))]
    }

    pub fn deny(&mut self, id: &str, now_ms: f64) -> Vec<RoomEffect> {
        let Some(me_id) = self.host_me_id() else { return Vec::new() };
        self.rt.answered.insert(id.to_owned(), AnsweredEntry { at: now_ms, refuse: Some(Refusal::Denied) });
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
            if self.is_out(&from) || self.rt.left.contains(&from) {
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
        } else {
            self.rt.unanswered = 0;
        }

        match msg {
            PartyMessage::Ping { from, sent, seq } => {
                if from == me_id {
                    if let Some(rtt) = round_trip(sent, now_ms) {
                        push_capped(&mut self.rt.rtts, 5, rtt);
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
                self.send_rules(&mut effects);
                self.send_timeline(None, now_ms, &mut effects);
            }
            PartyMessage::Bye { from } if from != me_id => {
                let who = self.state_member(&from);
                self.rt.left.insert(from.clone());
                self.rt.known.remove(&from);
                self.rt.heard.remove(&from);
                self.rt.pinged.remove(&from);
                self.rt.listed.retain(|m| m.id() != from);
                self.rt.missing.remove(&from);
                if let Some(w) = who {
                    self.note_left(w, now_ms);
                }
                self.refresh_members(now_ms);
            }
            PartyMessage::Rules { from, rules } => self.on_rules(&me_id, from, rules, now_ms, wall_ms, &mut effects),
            PartyMessage::Admit { from, to } => {
                if from != me_id && self.is_host_id(&from) && to != me_id && self.rt.admitted.insert(to.clone()) {
                    self.refresh_members(now_ms);
                }
                if to == me_id && self.in_room(&from) && from != me_id {
                    if self.active_me_id().is_some() {
                        self.renew("the host still has me knocking", now_ms, &mut effects);
                    }
                    self.let_in(now_ms, &mut effects);
                }
            }
            PartyMessage::Refuse { from, to, why }
                if to == me_id
                    && self.state.as_ref().is_some_and(|s| s.knocking)
                    && self.in_room(&from)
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
            PartyMessage::At { from, video_id, position, paused, lag, stalled } if self.in_room(&from) => {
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
        let from_host = self.is_host_id(&from) || cur.host.as_deref() == Some(from.as_str()) || cur.v == 0;
        let handed_over = self.is_host_id(&from) && from != self.rt.rules_by && self.rt.presence_seen;
        if (!handed_over && (rules.v < cur.v || (rules.v == cur.v && from <= self.rt.rules_by)))
            || !from_host
            || (self.rt.presence_seen && !self.in_room(&from) && from != me_id)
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
        self.rt.rules_by = from;
        if let Some(st) = &mut self.state {
            st.rules = rules.clone();
            if st.knocking && rules.approve {
                self.rt.join_timeout_at = None;
            }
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
        let relay = tl.by != from;
        if relay && !self.rt.presence_seen {
            self.rt.early_relay = Some(raw.clone());
            return;
        }
        let cur = self.state.as_ref().and_then(|s| s.playback.clone());
        let host_id = self.state.as_ref().and_then(|s| s.host_id.clone());
        let refused = no.as_ref().is_some_and(|n| {
            cur.as_ref()
                .is_some_and(|c| host_id.as_deref() == Some(from) && n.v == c.timeline.v && n.by == c.timeline.by)
        });
        if refused {
            if let Some(c) = cur.as_ref().filter(|c| c.timeline.by == me_id) {
                self.rt.refused_v = self.rt.refused_v.max(c.timeline.v);
            }
        }
        let member_ids: Option<Vec<String>> = self
            .rt
            .presence_seen
            .then(|| self.state.as_ref().map(|s| s.members.iter().map(|m| m.id().to_owned()).collect()))
            .flatten();
        let cur_ref = cur.as_ref().map(|c| TimelineRef { v: c.timeline.v, by: c.timeline.by.clone() });
        let host_only = self.state.as_ref().is_some_and(|s| s.rules.control == RoomControl::Host);
        let takes = refused
            || if relay {
                self.relay_takes(from, cur.as_ref(), &tl)
            } else {
                takes_over(cur_ref.as_ref(), &tl, member_ids.as_deref(), host_id.as_deref(), host_only)
            };
        if !takes {
            let ahead =
                cur.as_ref().is_some_and(|c| c.timeline.v > tl.v || (c.timeline.v == tl.v && c.timeline.by > tl.by));
            if since(self.rt.last_answer, now_ms) >= ANSWER_MS {
                if ahead && self.active_me_id().is_some() {
                    self.rt.last_answer = Some(now_ms);
                    self.send_timeline(None, now_ms, effects);
                } else if !ahead && cur.is_some() && self.is_host() && !relay {
                    self.rt.last_answer = Some(now_ms);
                    self.send_timeline(Some(TimelineRef { v: tl.v, by: tl.by }), now_ms, effects);
                }
            }
            return;
        }
        let next = Playback { at_ms: now_ms - (tl.lag + self.my_lag()) * 1000.0, timeline: tl.clone() };
        if let Some(c) = cur.as_ref().filter(|c| tl.v != c.timeline.v || tl.by != c.timeline.by) {
            self.describe_change(c, &next, now_ms);
        }
        if let Some(st) = &mut self.state {
            st.playback = Some(next);
        }
        self.rt.paused_hb_sent_v = None;
        self.bump_rev();
        if self.state.as_ref().is_some_and(|s| s.knocking && s.rules.v == 0) {
            self.let_in(now_ms, effects);
        }
        self.check_joined(effects);
        self.host_duty(now_ms, wall_ms, effects);
    }

    pub fn handle_presence(&mut self, list: Vec<PartyPresence>, now_ms: f64, wall_ms: f64) -> Vec<RoomEffect> {
        let mut effects = Vec::new();
        let (Some(me_id), Some(_)) = (self.self_member.as_ref().map(|m| m.id.clone()), &self.state) else {
            return effects;
        };
        let filtered: Vec<Member> =
            list.into_iter().filter(|m| !self.rt.left.contains(&m.id)).map(Member::from_presence).collect();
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
                if !after.contains(m.id()) && !m.presence.knock && m.id() != me_id {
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
        self.refresh_members(now_ms);
        if let Some(raw) = self.rt.early_relay.take() {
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
        if self.rt.join_timeout_at.is_some_and(|at| now_ms >= at) {
            self.rt.join_timeout_at = None;
            self.join_timed_out(now_ms, &mut effects);
            if self.state.is_none() {
                return effects;
            }
        }
        let steady =
            self.rt.rtts.len() >= 3 && self.rt.missing.is_empty() && self.rt.stale_since.is_none() && self.is_live();
        if advance_timer(&mut self.rt.next_ping_at, now_ms, if steady { STEADY_PING_MS } else { PING_MS }) {
            self.send_ping(now_ms, &mut effects);
        }
        let paused_v =
            self.state.as_ref().and_then(|s| s.playback.as_ref()).filter(|p| p.timeline.paused).map(|p| p.timeline.v);
        let hb_step =
            if paused_v.is_some() && paused_v == self.rt.paused_hb_sent_v { PAUSED_HEARTBEAT_MS } else { HEARTBEAT_MS };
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
        self.rt.entry_sent.push(now_ms);
        self.rt.unconfirmed += 1;
        if self.rt.stale_since.is_some() {
            self.rt.stale_since = Some(now_ms);
        }
        self.rt.sent_seq = me.seq;
        effects.push(RoomEffect::Track(me));
    }

    fn reopen(&mut self, why: &str, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        self.say(now_ms, why);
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
        effects.push(RoomEffect::Reconnect);
    }

    fn join_timed_out(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if self.state.as_ref().is_some_and(|s| !s.knocking && s.playback.is_some()) {
            return;
        }
        if self.rt.room_seen && now_ms - self.rt.join_started < JOIN_GIVE_UP_MS {
            self.rt.join_timeout_at = Some(now_ms + JOIN_TIMEOUT_MS);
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
        effects.extend(self.leave_party(now_ms));
        effects.push(RoomEffect::JoinFailed(msg.to_owned()));
    }

    fn check_joined(&mut self, effects: &mut Vec<RoomEffect>) {
        if self.pending_join && self.state.as_ref().is_some_and(|s| !s.knocking && s.playback.is_some()) {
            self.pending_join = false;
            effects.push(RoomEffect::Joined);
        }
    }

    fn let_in(&mut self, now_ms: f64, effects: &mut Vec<RoomEffect>) {
        if self.state.as_ref().is_none_or(|s| !s.knocking) {
            return;
        }
        self.rt.join_timeout_at = None;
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
        if !host && (st.rules.control != RoomControl::Everyone || self.in_room(&tl.by)) {
            return false;
        }
        let Some(c) = cur else { return true };
        if tl.v < c.timeline.v || (tl.v == c.timeline.v && tl.by < c.timeline.by) {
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
            .filter(|m| m.presence.knock && self.rt.answered.get(m.id()).and_then(|a| a.refuse).is_none())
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
        if self.rt.presence_seen && before.is_some() && host_id.is_some() && before != host_id {
            let who = host_id.as_deref().and_then(|h| members.iter().find(|m| m.id() == h).cloned());
            self.push_note(who, "is now the host", false, now_ms);
        }
    }

    fn duty(&mut self, now_ms: f64, wall_ms: f64, effects: &mut Vec<RoomEffect>) {
        let (Some(st), Some(me_id)) = (&self.state, self.self_member.as_ref().map(|m| m.id.clone())) else { return };
        let live = st.status == PartyStatus::Live;
        if st.playback.is_none() && live && since(self.rt.last_hello, now_ms) >= HEAL_MS {
            self.send_hello(now_ms, effects);
        }
        if self.rt.stale_since.is_some_and(|s| now_ms - s >= HEAL_MS) && self.rt.pending_entry_at.is_none() && live {
            self.rt.stale_since = Some(now_ms);
            if self.rt.unconfirmed >= 2 {
                self.reopen("presence entry stayed stale: reconnecting", now_ms, effects);
            } else {
                self.schedule_entry(0.0, now_ms);
                self.flush_pending_entry(now_ms, effects);
            }
        }

        let mut gone = false;
        if !self.rt.missing.is_empty() {
            let missing_ids: Vec<String> = self.rt.missing.keys().cloned().collect();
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
            for id in self.rt.pinged.keys().cloned().collect::<Vec<_>>() {
                self.ask_if_stale(&id, now_ms, effects);
            }
        }
        if !self.rt.heard.is_empty() {
            let need_ask: Vec<String> = self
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
        self.host_duty(now_ms, wall_ms, effects);
    }

    fn host_duty(&mut self, now_ms: f64, wall_ms: f64, effects: &mut Vec<RoomEffect>) {
        let Some(me_id) = self.host_me_id() else { return };
        let Some(st) = &self.state else { return };
        let Some(p) = st.playback.clone() else { return };
        if st.rules.host.as_deref().is_some_and(|h| h != me_id) {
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

        let (locked, approve, wait_rule, stall_rule) =
            (st.rules.locked, st.rules.approve, st.rules.wait, st.rules.stall && !p.timeline.paused);
        let members = st.members.clone();
        let knocking: Vec<String> = self
            .rt
            .listed
            .iter()
            .filter(|m| {
                m.presence.knock
                    && !self.is_out(m.id())
                    && self.rt.answered.get(m.id()).and_then(|a| a.refuse) != Some(Refusal::Denied)
            })
            .map(|m| m.id().to_owned())
            .collect();
        for id in knocking {
            let prev = self.rt.answered.get(&id).cloned();
            if prev.as_ref().is_some_and(|a| now_ms - a.at < DUTY_MS) {
                continue;
            }
            if locked {
                self.rt.answered.insert(id.clone(), AnsweredEntry { at: now_ms, refuse: Some(Refusal::Locked) });
                effects.push(RoomEffect::Send(json!({ "t": "refuse", "from": me_id, "to": id, "why": "locked" })));
            } else if prev.as_ref().is_some_and(|a| a.refuse.is_none()) || !approve {
                effects.extend(self.admit(&id, now_ms));
            }
        }

        for m in &members {
            if wait_rule && m.presence.waiting && !m.presence.away && !m.lost {
                self.rt.waiting_since.entry(m.id().to_owned()).or_insert(wall_ms);
            } else {
                self.rt.waiting_since.remove(m.id());
            }
        }
        self.rt.waiting_since.retain(|id, _| members.iter().any(|m| m.id() == id));
        let loading =
            members.iter().any(|m| self.rt.waiting_since.get(m.id()).is_some_and(|s| wall_ms - *s < HOLD_MAX_MS));

        let stalled = self.stalls_held(&members, stall_rule, now_ms);
        let hold = loading || !stalled.is_empty();
        if hold == p.timeline.held {
            return;
        }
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

    fn is_stalled(&self, m: &Member, now_ms: f64) -> bool {
        self.state
            .as_ref()
            .and_then(|s| s.positions.get(m.id()))
            .filter(|at| now_ms - at.at_ms < LIVE_MS)
            .and_then(|at| at.stalled)
            .unwrap_or(m.presence.buffering)
    }

    fn stall_position(&self, stalled: &[Member], p: &Playback, now_ms: f64) -> f64 {
        let room = p.expected_position(now_ms);
        let Some(st) = &self.state else { return room };
        stalled
            .iter()
            .filter_map(|m| st.positions.get(m.id()))
            .filter(|at| {
                at.video_id == p.timeline.media.video_id
                    && at.paused
                    && room - at.position > 0.0
                    && room - at.position <= STALL_REWIND_MAX
            })
            .map(|at| at.position)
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
    PartyPresence { id, name, avatar, joined_at, waiting: knock, away: false, buffering: false, knock, seq: 1 }
}

fn push_capped<T>(v: &mut Vec<T>, max: usize, item: T) {
    if v.len() >= max {
        v.remove(0);
    }
    v.push(item);
}

fn advance_timer(slot: &mut Option<f64>, now_ms: f64, step: f64) -> bool {
    let Some(t) = slot.as_mut() else { return false };
    if now_ms < *t {
        return false;
    }
    while *t <= now_ms {
        *t += step;
    }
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
}
