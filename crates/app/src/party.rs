//! Watch Party session manager on [`crate::AppCore`], combining [`polar_party::PartyRoom`],
//! [`polar_party::PresenceTracker`], [`polar_party::PartyFollower`], and Supabase Realtime
//! Phoenix v1 WebSocket framing so native iOS/Swift only runs a thin `URLSessionWebSocketTask`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use polar_party::{
    encode_access_token, encode_broadcast, encode_heartbeat, encode_join, encode_leave, encode_track, party_topic,
    phoenix::decode_frame_with_heartbeat, realtime_ws_url, ActPatch, ConnectionEvent, EngineSnapshot, FollowerCommand,
    InboundFrame, Member, PartyExit, PartyFollower, PartyMedia, PartyRoom, PartyState, PartyStatus, PresenceTracker,
    RoomEffect, RulesPatch,
};
use ring::digest::{digest, SHA256};
use uuid::Uuid;

use crate::core::{AppCore, AppError};
use crate::locks::Locked;
use crate::platform::AppEvent;
use crate::store::now;

const PHOENIX_HEARTBEAT_MS: f64 = 25_000.0;
const PHOENIX_ACK_TIMEOUT_MS: f64 = 12_000.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartySocketPlan {
    pub ws_url: String,
    pub topic: String,
    pub join_frame: String,
}

#[derive(Debug, Clone, Default)]
pub struct PartyOutbound {
    pub frames: Vec<String>,
    pub reconnect: bool,
    pub close: bool,
}

pub struct PartyService {
    inner: Mutex<PartyInner>,
}

struct PartyInner {
    epoch: Instant,
    room: PartyRoom,
    presence: PresenceTracker,
    follower: Option<PartyFollower>,
    topic: Option<String>,
    ref_seq: u64,
    join_ref: u64,
    join_sent_ms: Option<f64>,
    last_ws_heartbeat_ms: f64,
    heartbeat_ref: Option<u64>,
    reset_rate: bool,
    last_system_error: String,
    /// How long the film in the player is.
    length: Option<f64>,
    /// How many seconds later the same moment comes in the version of this player, and of which video.
    offset: (String, f64),
}

impl Default for PartyService {
    fn default() -> Self {
        Self::new()
    }
}

impl PartyService {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(PartyInner {
                epoch: Instant::now(),
                room: PartyRoom::new(),
                presence: PresenceTracker::default(),
                follower: None,
                topic: None,
                ref_seq: 0,
                join_ref: 0,
                join_sent_ms: None,
                last_ws_heartbeat_ms: 0.0,
                heartbeat_ref: None,
                reset_rate: false,
                last_system_error: String::new(),
                length: None,
                offset: Default::default(),
            }),
        }
    }

    fn now_ms(inner: &PartyInner) -> f64 {
        inner.epoch.elapsed().as_secs_f64() * 1000.0
    }

    fn next_ref(inner: &mut PartyInner) -> u64 {
        inner.ref_seq += 1;
        inner.ref_seq
    }

    /// The same for one account in one room, and useless anywhere else.
    fn key_of(user_id: &str, code: &str) -> String {
        let hash = digest(&SHA256, format!("polarity party {code} {user_id}").as_bytes());
        hash.as_ref().iter().take(16).fold("k_".to_owned(), |key, byte| format!("{key}{byte:02x}"))
    }

    fn offset(inner: &PartyInner) -> f64 {
        let on = inner.room.state().and_then(|s| s.playback.as_ref()).map(|p| &p.timeline.media.video_id);
        if on == Some(&inner.offset.0) {
            inner.offset.1
        } else {
            0.0
        }
    }

    fn act(inner: &mut PartyInner, cmd: FollowerCommand, now: f64, wall: f64) -> PartyOutbound {
        let FollowerCommand::Act { paused, position } = cmd else { return PartyOutbound::default() };
        let position = position.map(|at| (at - Self::offset(inner)).max(0.0));
        let (_, fx) = inner.room.party_act(ActPatch { paused, position, ..Default::default() }, now, wall);
        Self::translate_effects(inner, fx)
    }

    fn clear_session(inner: &mut PartyInner) {
        inner.offset = Default::default();
        inner.topic = None;
        inner.join_ref = 0;
        inner.join_sent_ms = None;
        inner.heartbeat_ref = None;
        inner.last_system_error.clear();
        inner.presence.clear();
        // Socket callbacks return network frames only. Hand the reset to the
        // next player callback, even when the room has already disappeared.
        inner.reset_rate |= inner.follower.take().is_some();
    }

    fn translate_effects(inner: &mut PartyInner, effects: Vec<RoomEffect>) -> PartyOutbound {
        let mut out = PartyOutbound::default();
        let push = |inner: &mut PartyInner, out: &mut PartyOutbound, encode: &dyn Fn(&str, u64, u64) -> String| {
            if let Some(topic) = inner.topic.clone() {
                let r = Self::next_ref(inner);
                out.frames.push(encode(&topic, r, inner.join_ref));
            }
        };
        for fx in effects {
            match fx {
                RoomEffect::Send(msg) => push(inner, &mut out, &|t, r, jr| encode_broadcast(t, &msg, r, jr)),
                RoomEffect::Track(p) => push(inner, &mut out, &|t, r, jr| encode_track(t, &p, r, jr)),
                RoomEffect::Reconnect => {
                    inner.heartbeat_ref = None;
                    inner.join_sent_ms = None;
                    inner.join_ref = 0;
                    out.reconnect = true;
                }
                RoomEffect::Close => {
                    push(inner, &mut out, &encode_leave);
                    Self::clear_session(inner);
                    out.close = true;
                }
                RoomEffect::JoinFailed(msg) => {
                    // PartyRoom stores the failure in PartyExit before closing.
                    // Leaving a pending join during a switch is not an error.
                    if inner.room.state().is_none() && inner.room.exit().is_some() {
                        inner.last_system_error = msg;
                    }
                }
                RoomEffect::Joined => {}
            }
        }
        out
    }
}

#[derive(Debug, Clone)]
pub struct PartySnapshotData {
    pub state: PartyState,
    pub expected_position: Option<f64>,
    pub behind_seconds: HashMap<String, f64>,
    /// Whose version is another one than that of the host, and by how many seconds it is longer.
    pub length_gaps: HashMap<String, f64>,
    /// Who the room is held for.
    pub waits_for: Vec<Member>,
    pub offset: f64,
}

impl AppCore {
    pub fn party_state(&self) -> Option<PartyState> {
        self.party.inner.locked().room.state().cloned()
    }

    /// Reads `PartyState`, `expected_position`, and per-member `behind` gaps under a single lock
    /// acquisition (eliminating `2 + M + K` lock round-trips on FFI polling).
    pub fn party_snapshot_data(&self) -> Option<PartySnapshotData> {
        let inner = self.party.inner.locked();
        let st = inner.room.state()?;
        let now = PartyService::now_ms(&inner);
        let offset = PartyService::offset(&inner);
        let expected_position = inner.room.expected_position(now).map(|at| at + offset);
        let (mut behind_seconds, mut length_gaps) = (HashMap::new(), HashMap::new());
        for m in st.members.iter().chain(st.knockers.iter()) {
            if let Some(gap) = inner.room.behind(m.id(), now) {
                behind_seconds.insert(m.id().to_owned(), gap);
            }
            if let Some(gap) = inner.room.length_gap(m.id()) {
                length_gaps.insert(m.id().to_owned(), gap);
            }
        }
        Some(PartySnapshotData {
            state: st.clone(),
            expected_position,
            behind_seconds,
            length_gaps,
            waits_for: inner.room.waits_for(now),
            offset,
        })
    }

    pub fn party_exit(&self) -> Option<PartyExit> {
        self.party.inner.locked().room.exit().cloned()
    }

    pub fn party_expected_position(&self) -> Option<f64> {
        let inner = self.party.inner.locked();
        inner.room.expected_position(PartyService::now_ms(&inner)).map(|at| at + PartyService::offset(&inner))
    }

    /// The same moment comes `offset` seconds later in the version of `video_id` in this player than in the room.
    pub fn party_set_offset(&self, video_id: &str, offset: f64) {
        if offset.is_finite() {
            self.party.inner.locked().offset = (video_id.to_owned(), offset);
            self.events.emit(AppEvent::PartyChanged);
        }
    }

    /// Goes on without whoever still loads.
    pub fn party_start_now(&self) -> PartyOutbound {
        self.party_fx(|r, now, wall| r.start_now(now, wall))
    }

    pub fn party_sync_everyone(&self, position: Option<f64>) -> (bool, PartyOutbound) {
        let offset = PartyService::offset(&self.party.inner.locked());
        let position = position.map(|at| (at - offset).max(0.0));
        self.party_bool(false, |r, now, wall| r.sync_everyone(position, now, wall))
    }

    pub fn party_behind(&self, member_id: &str) -> Option<f64> {
        let inner = self.party.inner.locked();
        inner.room.behind(member_id, PartyService::now_ms(&inner))
    }

    pub fn party_log(&self, about: &[String]) -> String {
        self.party.inner.locked().room.party_log(about)
    }

    fn party_run<R>(
        &self,
        emit_if_changed: bool,
        f: impl FnOnce(&mut PartyInner, f64, f64) -> (R, Vec<RoomEffect>),
    ) -> (R, PartyOutbound) {
        let (res, out, changed) = {
            let mut inner = self.party.inner.locked();
            let (now, wall) = (PartyService::now_ms(&inner), now() as f64);
            let rev_before = inner.room.state_rev();
            let (res, fx) = f(&mut inner, now, wall);
            let changed = inner.room.state_rev() != rev_before;
            (res, PartyService::translate_effects(&mut inner, fx), changed)
        };
        if emit_if_changed && changed {
            self.events.emit(AppEvent::PartyChanged);
        }
        (res, out)
    }

    fn party_fx(&self, f: impl FnOnce(&mut PartyRoom, f64, f64) -> Vec<RoomEffect>) -> PartyOutbound {
        self.party_run(true, |inner, now, wall| ((), f(&mut inner.room, now, wall))).1
    }

    fn party_bool(
        &self,
        emit_if_changed: bool,
        f: impl FnOnce(&mut PartyRoom, f64, f64) -> (bool, Vec<RoomEffect>),
    ) -> (bool, PartyOutbound) {
        let (ok, out) = self.party_run(emit_if_changed, |inner, now, wall| f(&mut inner.room, now, wall));
        if !emit_if_changed && ok {
            self.events.emit(AppEvent::PartyChanged);
        }
        (ok, out)
    }

    fn party_close(&self, f: impl FnOnce(&mut PartyRoom, f64) -> Vec<RoomEffect>) -> PartyOutbound {
        let out = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let fx = f(&mut inner.room, now);
            PartyService::translate_effects(&mut inner, fx)
        };
        self.events.emit(AppEvent::PartyChanged);
        out
    }

    /// Starts hosting a new watch party on `media` and returns the generated 6-character code.
    pub fn party_start(&self, media: PartyMedia, position: f64, paused: bool) -> (String, PartyOutbound) {
        let (name, avatar) = self.account.active_profile_display();
        let member_id = Uuid::new_v4().to_string();
        let user_id = self.account.user_id();
        let (code, out, changed) = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let rev_before = inner.room.state_rev();
            let (code, fx) = inner.room.start_party(None, member_id, name, avatar, media, position, paused, now);
            // Translate leave_party effects (bye + phx_leave) while inner.topic still addresses the previous room.
            let out = PartyService::translate_effects(&mut inner, fx);
            PartyService::clear_session(&mut inner);
            inner.room.identify(user_id.map(|id| PartyService::key_of(&id, &code)));
            inner.topic = Some(party_topic(&code));
            let changed = inner.room.state_rev() != rev_before;
            (code, out, changed)
        };
        if changed {
            self.events.emit(AppEvent::PartyChanged);
        }
        (code, out)
    }

    /// Begins joining an existing watch party by 6-character code.
    pub fn party_join(&self, code_input: &str) -> Result<(String, PartyOutbound), AppError> {
        let (name, avatar) = self.account.active_profile_display();
        let member_id = Uuid::new_v4().to_string();
        let user_id = self.account.user_id();
        let (res, out, changed) = {
            let mut inner = self.party.inner.locked();
            let (now, wall) = (PartyService::now_ms(&inner), now() as f64);
            let prev_code = inner.room.state().map(|s| s.code.clone());
            let rev_before = inner.room.state_rev();
            match inner.room.join_party(code_input, member_id, name, avatar, now, wall) {
                Ok((code, fx)) => {
                    let transitioned = prev_code.as_deref() != Some(code.as_str());
                    // Translate leave_party effects (bye + phx_leave) against the previous room's topic.
                    let out = PartyService::translate_effects(&mut inner, fx);
                    if transitioned {
                        PartyService::clear_session(&mut inner);
                        inner.room.identify(user_id.map(|id| PartyService::key_of(&id, &code)));
                        inner.topic = Some(party_topic(&code));
                    }
                    let changed = inner.room.state_rev() != rev_before;
                    (Ok(code), out, changed)
                }
                Err(e) => (Err(AppError::Invalid(e)), PartyOutbound::default(), false),
            }
        };
        let code = res?;
        if changed {
            self.events.emit(AppEvent::PartyChanged);
        }
        Ok((code, out))
    }

    /// Leaves the active watch party immediately and returns outbound `bye` + `phx_leave` frames.
    pub fn party_leave(&self) -> PartyOutbound {
        self.party_close(|r, now| r.leave_party(now))
    }

    /// Builds the WebSocket URL and `phx_join` frame for the active party using the signed-in
    /// Supabase session token.
    pub async fn party_socket_plan(&self) -> Result<PartySocketPlan, AppError> {
        let (client, token) = self.account.authed().await?;
        let cfg = client.config();
        let ws_url = realtime_ws_url(&cfg.url, &cfg.publishable_key).map_err(AppError::Invalid)?;
        let mut inner = self.party.inner.locked();
        let st =
            inner.room.state().cloned().ok_or_else(|| AppError::Invalid("Not currently in a watch party.".into()))?;
        let topic = party_topic(&st.code);
        let r = PartyService::next_ref(&mut inner);
        inner.join_ref = r;
        inner.heartbeat_ref = None;
        inner.last_system_error.clear();
        inner.presence.clear();
        inner.topic = Some(topic.clone());
        inner.last_ws_heartbeat_ms = PartyService::now_ms(&inner);
        inner.join_sent_ms = Some(inner.last_ws_heartbeat_ms);
        let join_frame = encode_join(&topic, &token, &st.me, r);
        Ok(PartySocketPlan { ws_url, topic, join_frame })
    }

    /// Refresh the active channel with the current signed-in session.
    pub async fn party_access_token_frame(&self) -> Result<String, AppError> {
        let (_, token) = self.account.authed().await?;
        let mut inner = self.party.inner.locked();
        let topic = inner
            .topic
            .clone()
            .filter(|_| inner.join_ref != 0 && inner.room.state().is_some_and(|s| s.status == PartyStatus::Live))
            .ok_or_else(|| AppError::Invalid("No active watch party channel.".into()))?;
        Ok(encode_access_token(&topic, &token, PartyService::next_ref(&mut inner)))
    }

    /// Processes an inbound Phoenix JSON text frame from the WebSocket and returns outbound frames.
    pub fn party_receive_frame(&self, raw_json: &str) -> PartyOutbound {
        self.party_run(true, |inner, now, wall| {
            let join_ref = (inner.join_ref != 0).then_some(inner.join_ref);
            let Some(frame) = inner
                .topic
                .as_deref()
                .and_then(|t| decode_frame_with_heartbeat(raw_json, t, join_ref, inner.heartbeat_ref))
            else {
                return ((), Vec::new());
            };
            let fx = match frame {
                InboundFrame::Joined => {
                    inner.join_sent_ms = None;
                    inner.room.handle_connection(ConnectionEvent::Joined, None, now)
                }
                InboundFrame::JoinError { setup, message } => {
                    inner.join_sent_ms = None;
                    inner.room.handle_connection(ConnectionEvent::Error { setup }, Some(&message), now)
                }
                InboundFrame::Closed { message } => {
                    inner.join_sent_ms = None;
                    let detail = if message.is_empty() { inner.last_system_error.clone() } else { message };
                    inner.room.handle_connection(ConnectionEvent::Closed, Some(&detail), now)
                }
                InboundFrame::SystemError(msg) => {
                    inner.last_system_error = msg;
                    Vec::new()
                }
                InboundFrame::Broadcast(val) => inner.room.handle_message(&val, now, wall),
                InboundFrame::PresenceState(map) => {
                    let members = inner.presence.apply_state(&map);
                    inner.room.handle_presence(members, now, wall)
                }
                InboundFrame::PresenceDiff { joins, leaves } => {
                    let members = inner.presence.apply_diff(&joins, &leaves);
                    inner.room.handle_presence(members, now, wall)
                }
                InboundFrame::HeartbeatAck => {
                    inner.heartbeat_ref = None;
                    Vec::new()
                }
                InboundFrame::Ignored => Vec::new(),
            };
            ((), fx)
        })
        .1
    }

    /// Notifies the party room that the underlying WebSocket closed or dropped unexpectedly.
    pub fn party_transport_closed(&self, reason: Option<&str>) -> PartyOutbound {
        self.party_fx(|r, now, _| r.handle_connection(ConnectionEvent::Closed, reason, now))
    }

    /// Advances periodic room timers (pings, host heartbeats, presence healing, note expiry) and
    /// emits a Phoenix WebSocket heartbeat every 25s. Only emits [`AppEvent::PartyChanged`] when
    /// user-visible room state actually changed (not on every no-op tick).
    pub fn party_tick(&self) -> PartyOutbound {
        let (out, changed) = {
            let mut inner = self.party.inner.locked();
            if inner.room.state().is_none() {
                return PartyOutbound::default();
            }
            let (now, wall) = (PartyService::now_ms(&inner), now() as f64);
            let rev_before = inner.room.state_rev();
            let elapsed = now - inner.last_ws_heartbeat_ms;
            let fx = if inner.join_sent_ms.is_some_and(|sent| now - sent >= PHOENIX_ACK_TIMEOUT_MS) {
                inner.join_sent_ms = None;
                inner.room.handle_connection(ConnectionEvent::Closed, Some("channel join timed out"), now)
            } else if inner.heartbeat_ref.is_some() && elapsed >= PHOENIX_ACK_TIMEOUT_MS {
                inner.heartbeat_ref = None;
                inner.room.handle_connection(ConnectionEvent::Closed, Some("heartbeat timed out"), now)
            } else {
                inner.room.tick(now, wall)
            };
            let mut out = PartyService::translate_effects(&mut inner, fx);
            if inner.join_ref != 0
                && inner.room.state().is_some_and(|s| s.status == PartyStatus::Live)
                && elapsed >= PHOENIX_HEARTBEAT_MS
            {
                inner.last_ws_heartbeat_ms = now;
                let r = PartyService::next_ref(&mut inner);
                inner.heartbeat_ref = Some(r);
                out.frames.push(encode_heartbeat(r));
            }
            let changed = inner.room.state_rev() != rev_before;
            (out, changed)
        };
        if changed || out.close || out.reconnect {
            self.events.emit(AppEvent::PartyChanged);
        }
        out
    }
    pub fn party_report_position(&self, video_id: &str, position: f64, paused: bool, stalled: bool) -> PartyOutbound {
        self.party_run(false, |inner, _, _| {
            let position = (position - PartyService::offset(inner)).max(0.0);
            ((), inner.room.report_position(video_id, position, paused, stalled, inner.length))
        })
        .1
    }

    pub fn party_send_chat(&self, text: &str) -> (bool, PartyOutbound) {
        self.party_bool(false, |r, _, wall| r.send_chat(text, Uuid::new_v4().to_string(), wall))
    }

    pub fn party_end(&self) -> PartyOutbound {
        self.party_close(|r, now| r.end_party(now))
    }

    // --- In-player Follower Sync --------------------------------------------

    fn party_follower_with<R>(
        &self,
        f: impl FnOnce(&mut PartyInner, f64, f64, Option<polar_party::Playback>) -> R,
    ) -> R {
        let (res, changed) = {
            let mut inner = self.party.inner.locked();
            let (now, wall) = (PartyService::now_ms(&inner), now() as f64);
            let rev_before = inner.room.state_rev();
            let offset = PartyService::offset(&inner);
            let mut pb = inner.room.state().filter(|s| !s.knocking).and_then(|s| s.playback.clone());
            if let Some(pb) = &mut pb {
                pb.timeline.position += offset;
            }
            let res = f(&mut inner, now, wall, pb);
            let changed = inner.room.state_rev() != rev_before;
            (res, changed)
        };
        if changed {
            self.events.emit(AppEvent::PartyChanged);
        }
        res
    }

    pub fn party_follower_attach(&self, video_id: &str) {
        let mut inner = self.party.inner.locked();
        inner.length = None;
        inner.follower = Some(PartyFollower::new(video_id));
    }

    pub fn party_follower_detach(&self) -> Vec<FollowerCommand> {
        let mut inner = self.party.inner.locked();
        let reset = std::mem::take(&mut inner.reset_rate);
        match inner.follower.take() {
            Some(mut f) => f.stop(),
            None if reset => vec![FollowerCommand::SetRate(1.0)],
            None => Vec::new(),
        }
    }

    pub fn party_follower_tick(&self, snapshot: EngineSnapshot) -> (Vec<FollowerCommand>, PartyOutbound) {
        self.party_follower_with(|inner, now, wall, pb| {
            inner.length = snapshot.started.then_some(snapshot.duration);
            let waits = inner.room.state().is_some_and(|s| s.rules.stall);
            if let Some(f) = &mut inner.follower {
                f.set_eager(waits);
            }
            let cmds = inner.follower.as_mut().map(|f| f.tick(pb.as_ref(), &snapshot, now)).unwrap_or_default();
            let (mut out, mut local_cmds) = (PartyOutbound::default(), Vec::new());
            if std::mem::take(&mut inner.reset_rate) {
                local_cmds.push(FollowerCommand::SetRate(1.0));
            }
            for cmd in cmds {
                if matches!(cmd, FollowerCommand::Act { .. }) {
                    let o = PartyService::act(inner, cmd, now, wall);
                    out.frames.extend(o.frames);
                    out.reconnect |= o.reconnect;
                    out.close |= o.close;
                } else {
                    local_cmds.push(cmd);
                }
            }
            (local_cmds, out)
        })
    }

    pub fn party_follower_on_play_pause(&self, snapshot: EngineSnapshot) -> PartyOutbound {
        self.party_follower_with(|inner, now, wall, pb| {
            let cmd = inner.follower.as_mut().and_then(|f| f.on_play_pause(pb.as_ref(), &snapshot, now));
            cmd.map(|cmd| PartyService::act(inner, cmd, now, wall)).unwrap_or_default()
        })
    }

    pub fn party_follower_on_seeking(&self, snapshot: EngineSnapshot) {
        self.party_follower_with(|inner, now, _, pb| {
            if let Some(f) = &mut inner.follower {
                f.on_seeking(pb.as_ref(), &snapshot, now);
            }
        });
    }

    pub fn party_follower_on_step(&self) {
        self.party_follower_with(|inner, now, _, pb| {
            if let Some(f) = &mut inner.follower {
                f.on_step(pb.as_ref(), now);
            }
        });
    }

    pub fn party_follower_restart(&self) {
        if let Some(f) = &mut self.party.inner.locked().follower {
            f.restart();
        }
    }

    pub fn party_follower_jump(&self, snapshot: EngineSnapshot) -> Vec<FollowerCommand> {
        self.party_follower_with(|inner, now, _, pb| {
            inner.follower.as_mut().map(|f| f.jump(pb.as_ref(), &snapshot, now)).unwrap_or_default()
        })
    }
}

macro_rules! party_delegates {
    (fx_now { $($n1:ident($a1:ident: $t1:ty) => $m1:ident;)* }
     fx_wall { $($n2:ident($a2:ident: $t2:ty) => $m2:ident;)* }
     bool_wall { $($n3:ident($e3:expr, $a3:ident: $t3:ty) => $m3:ident;)* }
     mut_emit { $($n4:ident($($a4:ident: $t4:ty),*) => $m4:ident;)* }) => {
        impl AppCore {
            $(pub fn $n1(&self, $a1: $t1) -> PartyOutbound { self.party_fx(|r, now, _| r.$m1($a1, now)) })*
            $(pub fn $n2(&self, $a2: $t2) -> PartyOutbound { self.party_fx(|r, now, wall| r.$m2($a2, now, wall)) })*
            $(pub fn $n3(&self, $a3: $t3) -> (bool, PartyOutbound) {
                self.party_bool($e3, |r, now, wall| r.$m3($a3, now, wall))
            })*
            $(pub fn $n4(&self, $($a4: $t4),*) {
                self.party.inner.locked().room.$m4($($a4),*);
                self.events.emit(AppEvent::PartyChanged);
            })*
            pub fn party_send_reaction(&self, emoji: &str) -> (bool, PartyOutbound) {
                self.party_bool(false, |r, now, _| r.send_reaction(emoji, now))
            }
        }
    };
}

party_delegates! {
    fx_now {
        party_set_waiting(waiting: bool) => set_waiting;
        party_set_buffering(buffering: bool) => set_buffering;
        party_set_away(away: bool) => set_away;
        party_deny(member_id: &str) => deny;
    }
    fx_wall {
        party_admit(member_id: &str) => welcome;
        party_set_rules(patch: RulesPatch) => set_rules;
        party_make_host(member_id: &str) => make_host;
        party_kick(member_id: &str) => kick;
    }
    bool_wall {
        party_act(true, patch: ActPatch) => party_act;
    }
    mut_emit {
        party_dismiss_exit() => dismiss_exit;
        party_sync_now() => sync_now;
        party_set_quiet(on: bool) => set_quiet;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use crate::platform::{AppEvent, ArcSecretStore, EventSink, PlatformPaths};

    use super::*;

    struct CountPartyEvents(AtomicUsize);

    impl EventSink for CountPartyEvents {
        fn emit(&self, event: AppEvent) {
            if matches!(event, AppEvent::PartyChanged) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    #[test]
    fn party_tick_and_noop_frames_suppress_spurious_party_changed_events() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Arc::new(CountPartyEvents(AtomicUsize::new(0)));
        let core =
            AppCore::open(PlatformPaths::under(dir.path().to_path_buf()), ArcSecretStore::unavailable(), sink.clone())
                .unwrap();

        let media = PartyMedia {
            kind: "movie".into(),
            meta_id: "tt0000001".into(),
            video_id: "tt0000001".into(),
            label: Some("Big Buck Bunny".into()),
            hint: None,
            url: None,
        };
        let (code, _) = core.party_start(media, 10.0, false);
        assert_eq!(code.len(), 6);
        assert_eq!(sink.0.load(Ordering::SeqCst), 1);

        // No-op ticks while nothing expires or changes must NOT emit PartyChanged.
        let _ = core.party_tick();
        let _ = core.party_tick();
        assert_eq!(sink.0.load(Ordering::SeqCst), 1);

        // Phoenix heartbeat ACK must NOT emit PartyChanged.
        let _ =
            core.party_receive_frame(r#"{"topic":"phoenix","event":"phx_reply","payload":{"status":"ok"},"ref":"1"}"#);
        assert_eq!(sink.0.load(Ordering::SeqCst), 1);

        // No-op set_waiting(false) when already false must NOT emit PartyChanged.
        let _ = core.party_set_waiting(false);
        assert_eq!(sink.0.load(Ordering::SeqCst), 1);

        // Single-lock snapshot returns state and expected position cleanly.
        let snap = core.party_snapshot_data().expect("active party snapshot");
        assert_eq!(snap.state.code, code);
        assert!(snap.expected_position.is_some());
    }

    #[test]
    fn party_v1_join_reply_presence_preservation_topic_switching_and_follower_events() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Arc::new(CountPartyEvents(AtomicUsize::new(0)));
        let core =
            AppCore::open(PlatformPaths::under(dir.path().to_path_buf()), ArcSecretStore::unavailable(), sink.clone())
                .unwrap();

        let media = PartyMedia {
            kind: "movie".into(),
            meta_id: "tt0000001".into(),
            video_id: "tt0000001".into(),
            label: Some("Big Buck Bunny".into()),
            hint: None,
            url: None,
        };
        let (code_a, _) = core.party_start(media.clone(), 10.0, false);
        let topic_a = party_topic(&code_a);

        // Simulate Phoenix v1 join_ref tracking and v1 phx_reply without `join_ref` field.
        {
            let mut inner = core.party.inner.locked();
            inner.join_ref = 7;
        }
        let v1_join_ok = serde_json::json!({
            "topic": topic_a,
            "event": "phx_reply",
            "payload": { "status": "ok", "response": {} },
            "ref": "7"
        })
        .to_string();
        let _ = core.party_receive_frame(&v1_join_ok);
        assert_eq!(core.party_state().unwrap().status, polar_party::PartyStatus::Live);

        // Populate PresenceTracker with a peer and verify invalid/same-room party_join preserves it.
        let presence_state = serde_json::json!({
            "topic": topic_a,
            "event": "presence_state",
            "payload": {
                "peer-1": { "metas": [{ "id": "peer-1", "name": "Bea", "avatar": "jade", "joinedAt": 10, "waiting": false, "seq": 1, "phx_ref": "r1" }] }
            }
        })
        .to_string();
        let _ = core.party_receive_frame(&presence_state);
        assert_eq!(core.party.inner.locked().presence.members().len(), 1);

        assert!(core.party_join("bad").is_err());
        assert_eq!(core.party.inner.locked().presence.members().len(), 1);

        let events_before_same = sink.0.load(Ordering::SeqCst);
        let (same_code, same_out) = core.party_join(&code_a).unwrap();
        assert_eq!(same_code, code_a);
        assert!(same_out.frames.is_empty());
        assert_eq!(core.party.inner.locked().presence.members().len(), 1);
        assert_eq!(sink.0.load(Ordering::SeqCst), events_before_same);

        // Follower play/pause mutation must emit AppEvent::PartyChanged.
        core.party_follower_attach("tt0000001");
        let playing_snap = EngineSnapshot {
            current_time: 10.0,
            duration: 600.0,
            paused: false,
            ended: false,
            playback_rate: 1.0,
            started: true,
            buffering: false,
        };
        let _ = core.party_follower_tick(playing_snap);
        let events_before_pause = sink.0.load(Ordering::SeqCst);
        let paused_snap = EngineSnapshot { paused: true, ..playing_snap };
        let pause_out = core.party_follower_on_play_pause(paused_snap);
        assert!(!pause_out.frames.is_empty());
        assert!(sink.0.load(Ordering::SeqCst) > events_before_pause);

        // Switching to a different room must address bye + phx_leave to the PREVIOUS room's topic.
        let other_code = if code_a == "XYZ789" { "ABC234" } else { "XYZ789" };
        let (code_b, switch_out) = core.party_join(other_code).unwrap();
        assert_eq!(code_b, other_code);
        assert!(switch_out.close);
        assert!(switch_out.frames.len() >= 2);
        for raw in &switch_out.frames {
            let v: serde_json::Value = serde_json::from_str(raw).unwrap();
            assert_eq!(v["topic"].as_str(), Some(topic_a.as_str()));
        }
        assert!(core.party.inner.locked().presence.members().is_empty());
        assert_eq!(core.party_follower_tick(playing_snap).0, vec![FollowerCommand::SetRate(1.0)]);
        assert!(core.party_follower_tick(playing_snap).0.is_empty());

        // Switching via party_start must likewise address leave frames to the previous topic (`code_b`).
        let topic_b = party_topic(&code_b);
        let (_code_c, start_out) = core.party_start(media, 0.0, false);
        assert!(start_out.close);
        for raw in &start_out.frames {
            let v: serde_json::Value = serde_json::from_str(raw).unwrap();
            assert_eq!(v["topic"].as_str(), Some(topic_b.as_str()));
        }
    }

    #[test]
    fn party_reconnects_on_missing_heartbeat_and_releases_player_on_failed_join() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Arc::new(CountPartyEvents(AtomicUsize::new(0)));
        let core =
            AppCore::open(PlatformPaths::under(dir.path().to_path_buf()), ArcSecretStore::unavailable(), sink).unwrap();
        let (code, _) = core.party_join("TEST42").unwrap();
        let topic = party_topic(&code);
        core.party_follower_attach("one");
        {
            let mut inner = core.party.inner.locked();
            inner.join_ref = 7;
            inner.ref_seq = 7;
            inner.last_ws_heartbeat_ms = -PHOENIX_HEARTBEAT_MS;
        }
        let joined = serde_json::json!({"topic":topic,"event":"phx_reply","payload":{"status":"ok"},"ref":"7"});
        core.party_receive_frame(&joined.to_string());
        assert!(core.party_tick().frames.iter().any(|f| f.contains("heartbeat")));
        let ack = serde_json::json!({"topic":"phoenix","event":"phx_reply","ref":7,"payload":{"status":"ok"}});
        core.party_receive_frame(&ack.to_string());
        {
            let mut inner = core.party.inner.locked();
            assert!(inner.heartbeat_ref.is_some());
            inner.last_ws_heartbeat_ms -= PHOENIX_ACK_TIMEOUT_MS;
        }
        assert!(core.party_tick().reconnect);
        assert!(core.party_tick().frames.is_empty());
        core.party.inner.locked().join_ref = 20;
        let denied =
            serde_json::json!({"topic":topic,"event":"phx_error","join_ref":"20","payload":{"reason":"permission"}});
        let out = core.party_receive_frame(&denied.to_string());
        assert!(out.close);
        assert!(core.party_state().is_none());
        assert!(core.party_exit().unwrap().text.contains("set up"));
        assert!(core.party.inner.locked().topic.is_none());
        assert_eq!(core.party_follower_detach(), vec![FollowerCommand::SetRate(1.0)]);
        assert!(core.party_follower_detach().is_empty());
    }

    #[test]
    fn party_transient_join_error_clears_join_sent_ms_and_follower_step_restart_work() {
        let dir = tempfile::tempdir().unwrap();
        let sink = Arc::new(CountPartyEvents(AtomicUsize::new(0)));
        let core =
            AppCore::open(PlatformPaths::under(dir.path().to_path_buf()), ArcSecretStore::unavailable(), sink).unwrap();
        let media = PartyMedia {
            kind: "movie".into(),
            meta_id: "tt0000001".into(),
            video_id: "tt0000001".into(),
            label: None,
            hint: None,
            url: None,
        };
        let (code, _) = core.party_start(media, 10.0, true);
        let topic = party_topic(&code);
        {
            let mut inner = core.party.inner.locked();
            inner.join_ref = 3;
            inner.join_sent_ms = Some(0.0);
        }
        // Transient JoinError { setup: false } must clear join_sent_ms and trigger reconnect.
        let transient = serde_json::json!({
            "topic": topic,
            "event": "phx_reply",
            "ref": "3",
            "payload": { "status": "error", "response": { "reason": "timeout" } }
        });
        let out = core.party_receive_frame(&transient.to_string());
        assert!(out.reconnect);
        assert!(core.party.inner.locked().join_sent_ms.is_none());

        // party_follower_on_step & party_follower_restart work without panic and reset follower state.
        core.party_follower_attach("tt0000001");
        let snap = EngineSnapshot {
            current_time: 10.0,
            duration: 600.0,
            paused: true,
            ended: false,
            playback_rate: 1.0,
            started: true,
            buffering: false,
        };
        let _ = core.party_follower_tick(snap);
        core.party_follower_on_step();
        core.party_follower_restart();
        // After restart, follower is unsynced so on_play_pause won't immediately broadcast.
        let out_after_restart = core.party_follower_on_play_pause(EngineSnapshot { paused: false, ..snap });
        assert!(out_after_restart.frames.is_empty());
    }
}
