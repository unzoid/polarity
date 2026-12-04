//! Watch Party session manager on [`crate::AppCore`], combining [`polar_party::PartyRoom`],
//! [`polar_party::PresenceTracker`], [`polar_party::PartyFollower`], and Supabase Realtime
//! Phoenix v1 WebSocket framing so native iOS/Swift only runs a thin `URLSessionWebSocketTask`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use polar_party::{
    decode_frame, encode_broadcast, encode_heartbeat, encode_join, encode_leave, encode_track, party_topic,
    realtime_ws_url, ActPatch, ConnectionEvent, EngineSnapshot, FollowerCommand, InboundFrame, PartyExit,
    PartyFollower, PartyMedia, PartyRoom, PartyState, PresenceTracker, RoomEffect, RulesPatch,
};
use uuid::Uuid;

use crate::core::{AppCore, AppError};
use crate::locks::Locked;
use crate::platform::AppEvent;

const PHOENIX_HEARTBEAT_MS: f64 = 25_000.0;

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
    last_ws_heartbeat_ms: f64,
    last_system_error: String,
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
                last_ws_heartbeat_ms: 0.0,
                last_system_error: String::new(),
            }),
        }
    }

    fn now_ms(inner: &PartyInner) -> f64 {
        inner.epoch.elapsed().as_secs_f64() * 1000.0
    }

    fn wall_ms() -> f64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
    }

    fn next_ref(inner: &mut PartyInner) -> u64 {
        inner.ref_seq += 1;
        inner.ref_seq
    }

    fn translate_effects(inner: &mut PartyInner, effects: Vec<RoomEffect>) -> PartyOutbound {
        let mut out = PartyOutbound::default();
        for fx in effects {
            match fx {
                RoomEffect::Send(msg) => {
                    if let Some(topic) = inner.topic.clone() {
                        let r = Self::next_ref(inner);
                        let jr = inner.join_ref;
                        out.frames.push(encode_broadcast(&topic, &msg, r, jr));
                    }
                }
                RoomEffect::Track(p) => {
                    if let Some(topic) = inner.topic.clone() {
                        let r = Self::next_ref(inner);
                        let jr = inner.join_ref;
                        out.frames.push(encode_track(&topic, &p, r, jr));
                    }
                }
                RoomEffect::Reconnect => {
                    out.reconnect = true;
                }
                RoomEffect::Close => {
                    if let Some(topic) = inner.topic.clone() {
                        let r = Self::next_ref(inner);
                        let jr = inner.join_ref;
                        out.frames.push(encode_leave(&topic, r, jr));
                    }
                    out.close = true;
                }
                RoomEffect::Joined | RoomEffect::JoinFailed(_) => {}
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
        let expected_position = inner.room.expected_position(now);
        let mut behind_seconds = HashMap::new();
        for m in st.members.iter().chain(st.knockers.iter()) {
            if let Some(gap) = inner.room.behind(m.id(), now) {
                behind_seconds.insert(m.id().to_owned(), gap);
            }
        }
        Some(PartySnapshotData { state: st.clone(), expected_position, behind_seconds })
    }

    pub fn party_exit(&self) -> Option<PartyExit> {
        self.party.inner.locked().room.exit().cloned()
    }

    pub fn party_dismiss_exit(&self) {
        self.party.inner.locked().room.dismiss_exit();
        self.events.emit(AppEvent::PartyChanged);
    }

    pub fn party_expected_position(&self) -> Option<f64> {
        let inner = self.party.inner.locked();
        inner.room.expected_position(PartyService::now_ms(&inner))
    }

    pub fn party_behind(&self, member_id: &str) -> Option<f64> {
        let inner = self.party.inner.locked();
        inner.room.behind(member_id, PartyService::now_ms(&inner))
    }

    pub fn party_log(&self, about: &[String]) -> String {
        self.party.inner.locked().room.party_log(about)
    }

    /// Starts hosting a new watch party on `media` and returns the generated 6-character code.
    pub fn party_start(&self, media: PartyMedia, position: f64, paused: bool) -> (String, PartyOutbound) {
        let (name, avatar) = self.account.active_profile_display();
        let member_id = Uuid::new_v4().to_string();
        let (code, out) = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            inner.presence.clear();
            inner.last_system_error.clear();
            let (code, fx) = inner.room.start_party(None, member_id, name, avatar, media, position, paused, now);
            inner.topic = Some(party_topic(&code));
            let out = PartyService::translate_effects(&mut inner, fx);
            (code, out)
        };
        self.events.emit(AppEvent::PartyChanged);
        (code, out)
    }

    /// Begins joining an existing watch party by 6-character code.
    pub fn party_join(&self, code_input: &str) -> Result<(String, PartyOutbound), AppError> {
        let (name, avatar) = self.account.active_profile_display();
        let member_id = Uuid::new_v4().to_string();
        let (code, out) = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let wall = PartyService::wall_ms();
            inner.presence.clear();
            inner.last_system_error.clear();
            let (code, fx) =
                inner.room.join_party(code_input, member_id, name, avatar, now, wall).map_err(AppError::Invalid)?;
            inner.topic = Some(party_topic(&code));
            let out = PartyService::translate_effects(&mut inner, fx);
            (code, out)
        };
        self.events.emit(AppEvent::PartyChanged);
        Ok((code, out))
    }

    /// Leaves the active watch party immediately and returns outbound `bye` + `phx_leave` frames.
    pub fn party_leave(&self) -> PartyOutbound {
        let out = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let fx = inner.room.leave_party(now);
            let out = PartyService::translate_effects(&mut inner, fx);
            inner.topic = None;
            inner.follower = None;
            inner.presence.clear();
            out
        };
        self.events.emit(AppEvent::PartyChanged);
        out
    }

    /// Builds the WebSocket URL and `phx_join` frame for the active party using the signed-in
    /// Supabase session token.
    pub async fn party_socket_plan(&self) -> Result<PartySocketPlan, AppError> {
        let client = self.account.client()?;
        let token = self.account.valid_access_token().await?;
        let cfg = client.config();
        let ws_url = realtime_ws_url(&cfg.url, &cfg.publishable_key).map_err(AppError::Invalid)?;
        let mut inner = self.party.inner.locked();
        let st =
            inner.room.state().cloned().ok_or_else(|| AppError::Invalid("Not currently in a watch party.".into()))?;
        let topic = party_topic(&st.code);
        let r = PartyService::next_ref(&mut inner);
        inner.join_ref = r;
        inner.topic = Some(topic.clone());
        inner.last_ws_heartbeat_ms = PartyService::now_ms(&inner);
        let join_frame = encode_join(&topic, &token, &st.me, r);
        Ok(PartySocketPlan { ws_url, topic, join_frame })
    }

    /// Processes an inbound Phoenix JSON text frame from the WebSocket and returns outbound frames.
    pub fn party_receive_frame(&self, raw_json: &str) -> PartyOutbound {
        let (out, changed) = {
            let mut inner = self.party.inner.locked();
            let Some(topic) = inner.topic.clone() else {
                return PartyOutbound::default();
            };
            let now = PartyService::now_ms(&inner);
            let wall = PartyService::wall_ms();
            let Some(frame) = decode_frame(raw_json, &topic) else {
                return PartyOutbound::default();
            };
            let rev_before = inner.room.state_rev();
            let fx = match frame {
                InboundFrame::Joined => inner.room.handle_connection(ConnectionEvent::Joined, None, now),
                InboundFrame::JoinError { setup, message } => {
                    inner.room.handle_connection(ConnectionEvent::Error { setup }, Some(&message), now)
                }
                InboundFrame::Closed { message } => {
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
                InboundFrame::HeartbeatAck | InboundFrame::Ignored => Vec::new(),
            };
            let changed = inner.room.state_rev() != rev_before;
            (PartyService::translate_effects(&mut inner, fx), changed)
        };
        if changed {
            self.events.emit(AppEvent::PartyChanged);
        }
        out
    }

    /// Notifies the party room that the underlying WebSocket closed or dropped unexpectedly.
    pub fn party_transport_closed(&self, reason: Option<&str>) -> PartyOutbound {
        let (out, changed) = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let rev_before = inner.room.state_rev();
            let fx = inner.room.handle_connection(ConnectionEvent::Closed, reason, now);
            let changed = inner.room.state_rev() != rev_before;
            (PartyService::translate_effects(&mut inner, fx), changed)
        };
        if changed {
            self.events.emit(AppEvent::PartyChanged);
        }
        out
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
            let now = PartyService::now_ms(&inner);
            let wall = PartyService::wall_ms();
            let rev_before = inner.room.state_rev();
            let fx = inner.room.tick(now, wall);
            let mut out = PartyService::translate_effects(&mut inner, fx);
            if now - inner.last_ws_heartbeat_ms >= PHOENIX_HEARTBEAT_MS {
                inner.last_ws_heartbeat_ms = now;
                let r = PartyService::next_ref(&mut inner);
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

    pub fn party_act(&self, patch: ActPatch) -> (bool, PartyOutbound) {
        let (ok, out, changed) = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let wall = PartyService::wall_ms();
            let rev_before = inner.room.state_rev();
            let (ok, fx) = inner.room.party_act(patch, now, wall);
            let changed = inner.room.state_rev() != rev_before;
            (ok, PartyService::translate_effects(&mut inner, fx), changed)
        };
        if changed {
            self.events.emit(AppEvent::PartyChanged);
        }
        (ok, out)
    }

    pub fn party_set_waiting(&self, waiting: bool) -> PartyOutbound {
        let (out, changed) = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let rev_before = inner.room.state_rev();
            let fx = inner.room.set_waiting(waiting, now);
            let changed = inner.room.state_rev() != rev_before;
            (PartyService::translate_effects(&mut inner, fx), changed)
        };
        if changed {
            self.events.emit(AppEvent::PartyChanged);
        }
        out
    }

    pub fn party_set_buffering(&self, buffering: bool) -> PartyOutbound {
        let (out, changed) = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let rev_before = inner.room.state_rev();
            let fx = inner.room.set_buffering(buffering, now);
            let changed = inner.room.state_rev() != rev_before;
            (PartyService::translate_effects(&mut inner, fx), changed)
        };
        if changed {
            self.events.emit(AppEvent::PartyChanged);
        }
        out
    }

    pub fn party_set_away(&self, away: bool) -> PartyOutbound {
        let (out, changed) = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let rev_before = inner.room.state_rev();
            let fx = inner.room.set_away(away, now);
            let changed = inner.room.state_rev() != rev_before;
            (PartyService::translate_effects(&mut inner, fx), changed)
        };
        if changed {
            self.events.emit(AppEvent::PartyChanged);
        }
        out
    }

    pub fn party_report_position(&self, video_id: &str, position: f64, paused: bool, stalled: bool) -> PartyOutbound {
        let mut inner = self.party.inner.locked();
        let fx = inner.room.report_position(video_id, position, paused, stalled);
        PartyService::translate_effects(&mut inner, fx)
    }

    pub fn party_send_reaction(&self, emoji: &str) -> (bool, PartyOutbound) {
        let (ok, out) = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let (ok, fx) = inner.room.send_reaction(emoji, now);
            (ok, PartyService::translate_effects(&mut inner, fx))
        };
        if ok {
            self.events.emit(AppEvent::PartyChanged);
        }
        (ok, out)
    }

    pub fn party_send_chat(&self, text: &str) -> (bool, PartyOutbound) {
        let (ok, out) = {
            let mut inner = self.party.inner.locked();
            let wall = PartyService::wall_ms();
            let (ok, fx) = inner.room.send_chat(text, Uuid::new_v4().to_string(), wall);
            (ok, PartyService::translate_effects(&mut inner, fx))
        };
        if ok {
            self.events.emit(AppEvent::PartyChanged);
        }
        (ok, out)
    }

    pub fn party_sync_now(&self) {
        self.party.inner.locked().room.sync_now();
        self.events.emit(AppEvent::PartyChanged);
    }

    pub fn party_sync_everyone(&self, position: Option<f64>) -> (bool, PartyOutbound) {
        let (ok, out) = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let wall = PartyService::wall_ms();
            let (ok, fx) = inner.room.sync_everyone(position, now, wall);
            (ok, PartyService::translate_effects(&mut inner, fx))
        };
        if ok {
            self.events.emit(AppEvent::PartyChanged);
        }
        (ok, out)
    }

    pub fn party_set_quiet(&self, on: bool) {
        self.party.inner.locked().room.set_quiet(on);
        self.events.emit(AppEvent::PartyChanged);
    }

    pub fn party_set_rules(&self, patch: RulesPatch) -> PartyOutbound {
        let out = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let wall = PartyService::wall_ms();
            let fx = inner.room.set_rules(patch, now, wall);
            PartyService::translate_effects(&mut inner, fx)
        };
        self.events.emit(AppEvent::PartyChanged);
        out
    }

    pub fn party_make_host(&self, member_id: &str) -> PartyOutbound {
        let out = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let wall = PartyService::wall_ms();
            let fx = inner.room.make_host(member_id, now, wall);
            PartyService::translate_effects(&mut inner, fx)
        };
        self.events.emit(AppEvent::PartyChanged);
        out
    }

    pub fn party_kick(&self, member_id: &str) -> PartyOutbound {
        let out = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let wall = PartyService::wall_ms();
            let fx = inner.room.kick(member_id, now, wall);
            PartyService::translate_effects(&mut inner, fx)
        };
        self.events.emit(AppEvent::PartyChanged);
        out
    }

    pub fn party_admit(&self, member_id: &str) -> PartyOutbound {
        let out = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let fx = inner.room.admit(member_id, now);
            PartyService::translate_effects(&mut inner, fx)
        };
        self.events.emit(AppEvent::PartyChanged);
        out
    }

    pub fn party_deny(&self, member_id: &str) -> PartyOutbound {
        let out = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let fx = inner.room.deny(member_id, now);
            PartyService::translate_effects(&mut inner, fx)
        };
        self.events.emit(AppEvent::PartyChanged);
        out
    }

    pub fn party_end(&self) -> PartyOutbound {
        let out = {
            let mut inner = self.party.inner.locked();
            let now = PartyService::now_ms(&inner);
            let fx = inner.room.end_party(now);
            let out = PartyService::translate_effects(&mut inner, fx);
            inner.topic = None;
            inner.follower = None;
            inner.presence.clear();
            out
        };
        self.events.emit(AppEvent::PartyChanged);
        out
    }

    // --- In-player Follower Sync --------------------------------------------

    pub fn party_follower_attach(&self, video_id: &str) {
        let mut inner = self.party.inner.locked();
        inner.follower = Some(PartyFollower::new(video_id));
    }

    pub fn party_follower_detach(&self) -> Vec<FollowerCommand> {
        let mut inner = self.party.inner.locked();
        inner.follower.take().map(|mut f| f.stop()).unwrap_or_default()
    }

    pub fn party_follower_tick(&self, snapshot: EngineSnapshot) -> (Vec<FollowerCommand>, PartyOutbound) {
        let mut inner = self.party.inner.locked();
        let now = PartyService::now_ms(&inner);
        let wall = PartyService::wall_ms();
        let pb = inner.room.state().and_then(|s| s.playback.clone());
        let cmds = inner.follower.as_mut().map(|f| f.tick(pb.as_ref(), &snapshot, now)).unwrap_or_default();
        let mut out = PartyOutbound::default();
        let mut local_cmds = Vec::new();
        for cmd in cmds {
            if let FollowerCommand::Act { paused, position } = cmd {
                let (_, fx) = inner.room.party_act(ActPatch { paused, position, ..Default::default() }, now, wall);
                let o = PartyService::translate_effects(&mut inner, fx);
                out.frames.extend(o.frames);
                out.reconnect |= o.reconnect;
                out.close |= o.close;
            } else {
                local_cmds.push(cmd);
            }
        }
        (local_cmds, out)
    }

    pub fn party_follower_on_play_pause(&self, snapshot: EngineSnapshot) -> PartyOutbound {
        let mut inner = self.party.inner.locked();
        let now = PartyService::now_ms(&inner);
        let wall = PartyService::wall_ms();
        let pb = inner.room.state().and_then(|s| s.playback.clone());
        let act = inner.follower.as_mut().and_then(|f| f.on_play_pause(pb.as_ref(), &snapshot, now));
        if let Some(FollowerCommand::Act { paused, position }) = act {
            let (_, fx) = inner.room.party_act(ActPatch { paused, position, ..Default::default() }, now, wall);
            return PartyService::translate_effects(&mut inner, fx);
        }
        PartyOutbound::default()
    }

    pub fn party_follower_on_seeking(&self, snapshot: EngineSnapshot) {
        let mut inner = self.party.inner.locked();
        let now = PartyService::now_ms(&inner);
        let pb = inner.room.state().and_then(|s| s.playback.clone());
        if let Some(f) = &mut inner.follower {
            f.on_seeking(pb.as_ref(), &snapshot, now);
        }
    }

    pub fn party_follower_jump(&self, snapshot: EngineSnapshot) -> Vec<FollowerCommand> {
        let mut inner = self.party.inner.locked();
        let now = PartyService::now_ms(&inner);
        let pb = inner.room.state().and_then(|s| s.playback.clone());
        inner.follower.as_mut().map(|f| f.jump(pb.as_ref(), &snapshot, now)).unwrap_or_default()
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
        let core = AppCore::open(
            PlatformPaths::under(dir.path().to_path_buf()),
            ArcSecretStore::unavailable(),
            sink.clone(),
        )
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
        let _ = core.party_receive_frame(r#"{"topic":"phoenix","event":"phx_reply","payload":{"status":"ok"},"ref":"1"}"#);
        assert_eq!(sink.0.load(Ordering::SeqCst), 1);

        // No-op set_waiting(false) when already false must NOT emit PartyChanged.
        let _ = core.party_set_waiting(false);
        assert_eq!(sink.0.load(Ordering::SeqCst), 1);

        // Single-lock snapshot returns state and expected position cleanly.
        let snap = core.party_snapshot_data().expect("active party snapshot");
        assert_eq!(snap.state.code, code);
        assert!(snap.expected_position.is_some());
    }
}
