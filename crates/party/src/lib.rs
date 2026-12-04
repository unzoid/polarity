//! Deterministic watch-party state machine (`room`), player follower sync (`follower`),
//! untrusted message validation (`messages`), pasted-link handling (`links`), and Supabase Realtime
//! Phoenix WebSocket framing (`phoenix`).

pub mod anchor;
pub mod edge_client;
pub mod follower;
pub mod links;
pub mod messages;
pub mod phoenix;
pub mod room;

pub use anchor::{media_id_hash, NtpClock, PllAction, PllController, TimelineAnchor, ANCHOR_VERSION, ANCHOR_WIRE_LEN};
pub use edge_client::{
    decode_control_message, decode_ntp_packet, encode_control_message, encode_ntp_packet, is_valid_edge_room_code,
    EdgeControlMessage, EdgeControlMode, EdgeInboundEvent, EdgeOutboundControl, EdgePartyClient, EdgePeer,
    EdgePlayerDirective, NtpPacket, MSG_KIND_NTP, NTP_WIRE_LEN,
};
pub use follower::{EngineSnapshot, FollowerCommand, PartyFollower, FOLLOW_MS};
pub use links::{
    check_link, is_link_id, is_stream_link, link_id, link_label, link_media, short_hash, youtube_id, youtube_link,
    LinkCheck,
};
pub use messages::{
    parse_member, parse_message, parse_presence_map, parse_rules, parse_timeline, PartyMedia, PartyMessage,
    PartyPresence, Refusal, RoomControl, RoomRules, StreamHint, Timeline, PARTY_REACTIONS,
};
pub use phoenix::{
    decode_frame, encode_access_token, encode_broadcast, encode_heartbeat, encode_join, encode_leave, encode_track,
    party_topic, realtime_ws_url, InboundFrame, PresenceTracker,
};
pub use room::{
    generate_code, member_status, normalize_code, ActPatch, ConnectionEvent, Member, MemberPosition, MemberStatus,
    PartyChatMessage, PartyExit, PartyNote, PartyReaction, PartyRoom, PartyState, PartyStatus, Playback, RoomEffect,
    RulesPatch, BEHIND_SHOWN, CODE_LENGTH, GONE_MS, SETTLE_MS,
};

#[cfg(test)]
mod sync_tests {
    //! Ports all 6 scenarios from `tests/partySync.test.ts` on a deterministic simulated clock,
    //! simulated Realtime hub, and simulated mpv-like media engine.

    use std::collections::{HashMap, HashSet};

    use serde_json::Value;

    use super::*;

    fn sample_media() -> PartyMedia {
        PartyMedia {
            kind: "series".into(),
            meta_id: "tt0000155".into(),
            video_id: "tt0000155:1:3".into(),
            label: Some("S1:E3 · The Lighthouse Keeper".into()),
            hint: None,
            url: None,
        }
    }

    fn drain_due<T>(queue: &mut Vec<(f64, T)>, now_ms: f64) -> Vec<T> {
        let (mut ready, mut rest) = (Vec::new(), Vec::new());
        for item in queue.drain(..) {
            if item.0 <= now_ms {
                ready.push(item.1)
            } else {
                rest.push(item)
            }
        }
        *queue = rest;
        ready
    }

    #[derive(Clone, Copy)]
    enum MediaEvent {
        Report(bool),
        FinishSeek,
        FinishLoad,
    }

    #[derive(Default)]
    struct FakeMedia {
        duration: f64,
        ended: bool,
        playback_rate: f64,
        started: bool,
        buffering: bool,
        playing: bool,
        pos: f64,
        last_ms: f64,
        skew: f64,
        engine_lag: f64,
        seek_ms: f64,
        pending_events: Vec<(f64, MediaEvent)>,
        extra_start_report: bool,
    }

    impl FakeMedia {
        fn new(now_ms: f64, skew: f64, engine_lag: f64, seek_ms: f64) -> Self {
            Self {
                duration: 3600.0,
                playback_rate: 1.0,
                buffering: true,
                last_ms: now_ms,
                skew,
                engine_lag,
                seek_ms,
                ..Default::default()
            }
        }

        fn settle(&mut self, now_ms: f64) {
            if self.playing && !self.buffering {
                self.pos += ((now_ms - self.last_ms) / 1000.0) * self.playback_rate * self.skew;
            }
            self.last_ms = now_ms;
        }

        fn current_time(&mut self, now_ms: f64) -> f64 {
            self.settle(now_ms);
            self.pos
        }

        fn snapshot(&mut self, now_ms: f64) -> EngineSnapshot {
            let current_time = self.current_time(now_ms);
            EngineSnapshot {
                current_time,
                duration: self.duration,
                paused: !self.playing,
                ended: self.ended,
                playback_rate: self.playback_rate,
                started: self.started,
                buffering: self.buffering,
            }
        }

        fn load(&mut self, start: f64, now_ms: f64, load_ms: f64) {
            self.pos = start;
            self.last_ms = now_ms;
            self.pending_events.push((now_ms + load_ms, MediaEvent::FinishLoad));
        }

        fn set_playing(&mut self, playing: bool, now_ms: f64) {
            self.pending_events.push((now_ms + self.engine_lag, MediaEvent::Report(playing)));
        }

        fn seek(&mut self, target: f64, now_ms: f64) {
            self.settle(now_ms);
            self.pos = target;
            self.buffering = true;
            self.pending_events.push((now_ms + self.seek_ms, MediaEvent::FinishSeek));
        }
    }

    enum Delivery {
        Joined(usize),
        Broadcast(usize, Value),
        Presence(usize, Vec<PartyPresence>),
        ServerTrack(usize, PartyPresence),
        ServerBroadcast(usize, Value),
        ServerClose(usize),
    }

    struct Peer {
        id: String,
        lag_ms: f64,
        room: PartyRoom,
        media: Option<FakeMedia>,
        follower: Option<PartyFollower>,
        next_follow_at: f64,
    }

    #[derive(Default)]
    struct SimWorld {
        now_ms: f64,
        peers: Vec<Peer>,
        connected: HashSet<usize>,
        metas: HashMap<String, PartyPresence>,
        queue: Vec<(f64, Delivery)>,
        drop_tracks: HashSet<String>,
        drop_messages: HashSet<String>,
    }

    impl SimWorld {
        fn new() -> Self {
            Self { now_ms: 1000.0, ..Default::default() }
        }

        fn add_peer(&mut self, id: &str, lag_ms: f64) -> usize {
            let idx = self.peers.len();
            self.peers.push(Peer {
                id: id.into(),
                lag_ms,
                room: PartyRoom::new(),
                media: None,
                follower: None,
                next_follow_at: f64::INFINITY,
            });
            idx
        }

        fn connect_peer(&mut self, idx: usize) {
            self.connected.insert(idx);
            self.queue.push((self.now_ms + self.peers[idx].lag_ms * 2.0, Delivery::Joined(idx)));
        }

        fn watch(&mut self, idx: usize, start: f64, skew: f64, engine_lag: f64, seek_ms: f64) {
            let mut m = FakeMedia::new(self.now_ms, skew, engine_lag, seek_ms);
            m.load(start, self.now_ms, 1500.0);
            self.peers[idx].media = Some(m);
            self.peers[idx].follower = Some(PartyFollower::new("tt0000155:1:3"));
            self.peers[idx].next_follow_at = self.now_ms + FOLLOW_MS as f64;
            let fx = self.peers[idx].room.set_away(false, self.now_ms);
            self.dispatch_effects(idx, fx);
        }

        fn stop_watching(&mut self, idx: usize) {
            if let Some(f) = &mut self.peers[idx].follower {
                let _ = f.stop();
            }
            self.peers[idx].follower = None;
            self.peers[idx].next_follow_at = f64::INFINITY;
            let fx = self.peers[idx].room.set_away(true, self.now_ms);
            self.dispatch_effects(idx, fx);
        }

        fn broadcast_presence(&mut self) {
            let list: Vec<PartyPresence> = self.metas.values().cloned().collect();
            for c in self.connected.iter().copied().collect::<Vec<_>>() {
                self.queue.push((self.now_ms + self.peers[c].lag_ms, Delivery::Presence(c, list.clone())));
            }
        }

        fn dispatch_effects(&mut self, idx: usize, effects: Vec<RoomEffect>) {
            let lag = self.peers[idx].lag_ms;
            for fx in effects {
                let ev = match fx {
                    RoomEffect::Send(msg) => (lag, Delivery::ServerBroadcast(idx, msg)),
                    RoomEffect::Track(p) => (lag, Delivery::ServerTrack(idx, p)),
                    RoomEffect::Reconnect => (lag * 2.0, Delivery::Joined(idx)),
                    RoomEffect::Close => (lag, Delivery::ServerClose(idx)),
                    RoomEffect::Joined | RoomEffect::JoinFailed(_) => continue,
                };
                self.queue.push((self.now_ms + ev.0, ev.1));
            }
        }

        fn seek_peer(&mut self, idx: usize, target: f64) {
            let peer = &mut self.peers[idx];
            if let Some(m) = &mut peer.media {
                m.seek(target, self.now_ms);
                let snap = m.snapshot(self.now_ms);
                let pb = peer.room.state().and_then(|s| s.playback.as_ref());
                if let Some(f) = &mut peer.follower {
                    f.on_seeking(pb, &snap, self.now_ms);
                }
            }
        }

        fn apply_follower_cmds(&mut self, idx: usize, cmds: Vec<FollowerCommand>) {
            for cmd in cmds {
                match cmd {
                    FollowerCommand::Play | FollowerCommand::Pause => {
                        if let Some(m) = &mut self.peers[idx].media {
                            m.set_playing(matches!(cmd, FollowerCommand::Play), self.now_ms);
                        }
                    }
                    FollowerCommand::Seek(t) => self.seek_peer(idx, t),
                    FollowerCommand::SetRate(r) => {
                        if let Some(m) = &mut self.peers[idx].media {
                            m.settle(self.now_ms);
                            m.playback_rate = r;
                        }
                    }
                    FollowerCommand::Act { paused, position } => {
                        let (_, fx) = self.peers[idx].room.party_act(
                            ActPatch { paused, position, ..Default::default() },
                            self.now_ms,
                            self.now_ms,
                        );
                        self.dispatch_effects(idx, fx);
                    }
                }
            }
        }

        fn peer_time(&mut self, idx: usize) -> f64 {
            self.peers[idx].media.as_mut().unwrap().current_time(self.now_ms)
        }

        fn peer_playing(&self, idx: usize) -> bool {
            self.peers[idx].media.as_ref().unwrap().playing
        }

        fn room_paused(&self, idx: usize) -> bool {
            self.peers[idx].room.state().unwrap().playback.as_ref().unwrap().timeline.paused
        }

        fn tick_follower(&mut self, idx: usize) {
            if let Some(snap) = self.peers[idx].media.as_mut().map(|m| m.snapshot(self.now_ms)) {
                let pb = self.peers[idx].room.state().and_then(|s| s.playback.clone());
                if let Some(cmds) = self.peers[idx].follower.as_mut().map(|f| f.tick(pb.as_ref(), &snap, self.now_ms)) {
                    self.apply_follower_cmds(idx, cmds);
                }
            }
        }

        fn user_playing(&mut self, idx: usize, playing: bool) {
            if let Some(m) = &mut self.peers[idx].media {
                m.set_playing(playing, self.now_ms);
            }
        }

        fn user_seek(&mut self, idx: usize, delta: f64) {
            let target = self.peer_time(idx) + delta;
            self.seek_peer(idx, target);
        }

        fn step(&mut self, dt_ms: f64) {
            let target = self.now_ms + dt_ms;
            while self.now_ms < target {
                self.now_ms = (self.now_ms + 50.0).min(target);
                for ev in drain_due(&mut self.queue, self.now_ms) {
                    match ev {
                        Delivery::Joined(idx) => {
                            let fx = self.peers[idx].room.handle_connection(ConnectionEvent::Joined, None, self.now_ms);
                            self.dispatch_effects(idx, fx);
                        }
                        Delivery::ServerBroadcast(idx, msg) => {
                            if !self.drop_messages.contains(&self.peers[idx].id) {
                                for c in self.connected.iter().copied().collect::<Vec<_>>() {
                                    self.queue.push((
                                        self.now_ms + self.peers[c].lag_ms,
                                        Delivery::Broadcast(c, msg.clone()),
                                    ));
                                }
                            }
                        }
                        Delivery::ServerTrack(idx, p) => {
                            let id = self.peers[idx].id.clone();
                            if self.connected.contains(&idx) && !self.drop_tracks.contains(&id) {
                                self.metas.insert(id, p);
                                self.broadcast_presence();
                            }
                        }
                        Delivery::ServerClose(idx) => {
                            self.connected.remove(&idx);
                            let id = self.peers[idx].id.clone();
                            self.metas.remove(&id);
                            self.broadcast_presence();
                        }
                        Delivery::Broadcast(idx, msg) => {
                            let fx = self.peers[idx].room.handle_message(&msg, self.now_ms, self.now_ms);
                            self.dispatch_effects(idx, fx);
                        }
                        Delivery::Presence(idx, list) => {
                            let fx = self.peers[idx].room.handle_presence(list, self.now_ms, self.now_ms);
                            self.dispatch_effects(idx, fx);
                        }
                    }
                }

                for idx in 0..self.peers.len() {
                    let due = self.peers[idx]
                        .media
                        .as_mut()
                        .map(|m| drain_due(&mut m.pending_events, self.now_ms))
                        .unwrap_or_default();
                    for ev in due {
                        match ev {
                            MediaEvent::FinishLoad => {
                                if let Some(m) = &mut self.peers[idx].media {
                                    m.settle(self.now_ms);
                                    m.buffering = false;
                                    m.playing = true;
                                    m.started = true;
                                    if m.extra_start_report {
                                        m.pending_events.push((self.now_ms + 100.0, MediaEvent::Report(true)));
                                    }
                                }
                                let fx = self.peers[idx].room.set_waiting(false, self.now_ms);
                                self.dispatch_effects(idx, fx);
                                self.tick_follower(idx);
                            }
                            MediaEvent::FinishSeek => {
                                if let Some(m) = &mut self.peers[idx].media {
                                    m.settle(self.now_ms);
                                    m.buffering = false;
                                }
                            }
                            MediaEvent::Report(playing) => {
                                let changed = self.peers[idx].media.as_mut().is_some_and(|m| {
                                    m.settle(self.now_ms);
                                    std::mem::replace(&mut m.playing, playing) != playing
                                });
                                if changed {
                                    let snap = self.peers[idx].media.as_mut().unwrap().snapshot(self.now_ms);
                                    let pb = self.peers[idx].room.state().and_then(|s| s.playback.clone());
                                    if let Some(cmd) = self.peers[idx]
                                        .follower
                                        .as_mut()
                                        .and_then(|f| f.on_play_pause(pb.as_ref(), &snap, self.now_ms))
                                    {
                                        self.apply_follower_cmds(idx, vec![cmd]);
                                    }
                                }
                            }
                        }
                    }
                }

                for idx in 0..self.peers.len() {
                    let fx = self.peers[idx].room.tick(self.now_ms, self.now_ms);
                    self.dispatch_effects(idx, fx);
                    if self.now_ms >= self.peers[idx].next_follow_at {
                        self.peers[idx].next_follow_at += FOLLOW_MS as f64;
                        self.tick_follower(idx);
                    }
                }
            }
        }

        fn status_of(&self, viewer: usize, member_id: &str) -> &'static str {
            self.peers[viewer]
                .room
                .state()
                .and_then(|st| {
                    st.members
                        .iter()
                        .find(|m| m.id() == member_id)
                        .map(|m| member_status(m, st.playback.as_ref()).as_str())
                })
                .unwrap_or("gone")
        }
    }

    fn party_of_two(skew_b: f64, lag_b: f64, seek_b: f64, pause_first: bool) -> (SimWorld, usize, usize) {
        let mut sim = SimWorld::new();
        let (a, b) = (sim.add_peer("member-1", 55.0), sim.add_peer("member-2", 80.0));
        sim.watch(a, 100.0, 1.0, 60.0, 400.0);
        sim.step(2000.0);
        let pos = sim.peer_time(a);
        let (code, fx) = sim.peers[a].room.start_party(
            Some("SYNC22".into()),
            "member-1".into(),
            "Ash".into(),
            "".into(),
            sample_media(),
            pos,
            false,
            sim.now_ms,
        );
        sim.dispatch_effects(a, fx);
        sim.connect_peer(a);
        sim.step(1000.0);
        if pause_first {
            sim.user_playing(a, false);
            sim.step(2000.0);
        }
        let (_, fx_b) = sim.peers[b]
            .room
            .join_party(&code, "member-2".into(), "Bea".into(), "".into(), sim.now_ms, sim.now_ms)
            .unwrap();
        sim.dispatch_effects(b, fx_b);
        sim.connect_peer(b);
        sim.step(1000.0);
        assert!(sim.peers[b].room.state().unwrap().playback.is_some());
        let start_b = sim.peers[b].room.party_position("tt0000155:1:3", sim.now_ms).unwrap();
        sim.watch(b, start_b, skew_b, lag_b, seek_b);
        (sim, a, b)
    }

    #[test]
    fn joining_a_paused_party_leaves_it_paused_at_same_frame() {
        let (mut sim, a, b) = party_of_two(1.0, 60.0, 400.0, true);
        sim.peers[b].media.as_mut().unwrap().extra_start_report = true;
        let mut ever_played_a = false;
        for _ in 0..300 {
            sim.step(50.0);
            ever_played_a |= !sim.room_paused(a) || sim.peer_playing(a);
        }
        assert!(!ever_played_a && sim.room_paused(b) && !sim.peer_playing(a) && !sim.peer_playing(b));
        let (ta, tb) = (sim.peer_time(a), sim.peer_time(b));
        assert!((ta - tb).abs() < 0.5, "ta={ta} tb={tb}");
        assert_eq!((sim.status_of(a, "member-2"), sim.status_of(b, "member-1")), ("Paused", "Paused"));
    }

    #[test]
    fn ten_minutes_of_play_with_pauses_and_seeks_keeps_drifting_players_within_one_second() {
        let (mut sim, a, b) = party_of_two(1.01, 120.0, 900.0, false);
        sim.peers[a].media.as_mut().unwrap().skew = 0.998;
        sim.step(10_000.0);
        let (mut worst, mut quiet_until) = (0.0_f64, 0_u32);
        for s in 1..=600_u32 {
            let acted = match s {
                60 => {
                    sim.user_playing(a, false);
                    true
                }
                70 => {
                    sim.user_playing(b, true);
                    true
                }
                150 => {
                    sim.user_seek(b, 300.0);
                    true
                }
                260 | 470 => {
                    sim.user_playing(b, false);
                    true
                }
                275 | 480 => {
                    sim.user_playing(a, true);
                    true
                }
                380 => {
                    sim.user_seek(a, -120.0);
                    true
                }
                _ => false,
            };
            if acted {
                quiet_until = s + 6;
            }
            sim.step(1000.0);
            if s > quiet_until {
                worst = worst.max((sim.peer_time(a) - sim.peer_time(b)).abs());
            }
        }
        assert!(worst < 1.0, "worst drift was {worst}s");
        let diff = (sim.peer_time(a) - sim.peer_time(b)).abs();
        assert!(diff < 0.65, "final diff was {diff}");
    }

    #[test]
    fn dropped_pause_message_heals_instead_of_splitting_timelines() {
        let (mut sim, a, b) = party_of_two(1.0, 60.0, 400.0, false);
        sim.step(5000.0);
        sim.drop_messages.insert("member-2".into());
        sim.user_playing(b, false);
        sim.step(300.0);
        sim.drop_messages.clear();
        sim.step(15_000.0);
        assert!(sim.room_paused(b) && !sim.peer_playing(a) && !sim.peer_playing(b));
        assert!((sim.peer_time(a) - sim.peer_time(b)).abs() < 0.5);
    }

    #[test]
    fn leaving_player_is_away_even_when_server_drops_presence() {
        let (mut sim, a, b) = party_of_two(1.0, 60.0, 400.0, false);
        sim.step(5000.0);
        assert_eq!(sim.status_of(a, "member-2"), "Watching");
        sim.stop_watching(b);
        sim.step(SETTLE_MS + 1000.0);
        assert_eq!((sim.status_of(a, "member-2"), sim.status_of(b, "member-2")), ("Away", "Away"));

        sim.metas.remove("member-2");
        sim.broadcast_presence();
        let mut saw_left = false;
        for _ in 0..((GONE_MS * 3.0) as u32 / 100) {
            sim.step(100.0);
            saw_left |= sim.peers[a].room.state().unwrap().notes.iter().any(|n| n.text == "left");
        }
        assert!(!saw_left);
        assert_eq!(sim.status_of(a, "member-2"), "Away");
        let ids = |idx: usize| sim.peers[idx].room.state().unwrap().members.iter().map(Member::id).collect::<Vec<_>>();
        assert_eq!(ids(a), ids(b));
    }

    #[test]
    fn leave_party_is_gone_immediately_for_everyone() {
        let (mut sim, a, b) = party_of_two(1.0, 60.0, 400.0, false);
        sim.step(5000.0);
        sim.stop_watching(b);
        let fx = sim.peers[b].room.leave_party(sim.now_ms);
        sim.dispatch_effects(b, fx);
        assert!(sim.peers[b].room.state().is_none());
        sim.step(500.0);
        assert_eq!(sim.status_of(a, "member-2"), "gone");
        assert!(sim.peers[a].room.state().unwrap().notes.iter().any(|n| n.text == "left"));
    }

    #[test]
    fn dropped_loaded_status_heals_and_releases_room_hold() {
        let (mut sim, a, b) = party_of_two(1.0, 60.0, 400.0, false);
        sim.drop_tracks.insert("member-2".into());
        sim.step(3000.0);
        assert_eq!(sim.status_of(b, "member-2"), "Watching");
        sim.drop_tracks.clear();
        sim.step(8000.0);
        assert_eq!(sim.status_of(a, "member-2"), "Watching");
        assert!(!sim.peers[a].room.state().unwrap().playback.as_ref().unwrap().timeline.held);
    }
}
