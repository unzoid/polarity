//! Deterministic watch-party state machine (`room`), player follower sync (`follower`),
//! untrusted message validation (`messages`), pasted-link handling (`links`), and Supabase Realtime
//! Phoenix WebSocket framing (`phoenix`).

pub mod follower;
pub mod links;
pub mod messages;
pub mod phoenix;
pub mod room;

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

    #[derive(Clone, Copy)]
    enum MediaEvent {
        Report(bool),
        FinishSeek,
        FinishLoad,
    }

    impl FakeMedia {
        fn new(now_ms: f64, skew: f64, engine_lag: f64, seek_ms: f64) -> Self {
            Self {
                duration: 3600.0,
                ended: false,
                playback_rate: 1.0,
                started: false,
                buffering: true,
                playing: false,
                pos: 0.0,
                last_ms: now_ms,
                skew,
                engine_lag,
                seek_ms,
                pending_events: Vec::new(),
                extra_start_report: false,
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
            let ct = self.current_time(now_ms);
            EngineSnapshot {
                current_time: ct,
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

        fn play(&mut self, now_ms: f64) {
            self.pending_events.push((now_ms + self.engine_lag, MediaEvent::Report(true)));
        }

        fn pause(&mut self, now_ms: f64) {
            self.pending_events.push((now_ms + self.engine_lag, MediaEvent::Report(false)));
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
            Self {
                now_ms: 1000.0,
                peers: Vec::new(),
                connected: HashSet::new(),
                metas: HashMap::new(),
                queue: Vec::new(),
                drop_tracks: HashSet::new(),
                drop_messages: HashSet::new(),
            }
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
            let lag = self.peers[idx].lag_ms;
            self.queue.push((self.now_ms + lag * 2.0, Delivery::Joined(idx)));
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

        fn lose_presence(&mut self, member_id: &str) {
            self.metas.remove(member_id);
            self.broadcast_presence();
        }

        fn broadcast_presence(&mut self) {
            let list: Vec<PartyPresence> = self.metas.values().cloned().collect();
            let clients: Vec<usize> = self.connected.iter().copied().collect();
            for c in clients {
                let lag = self.peers[c].lag_ms;
                self.queue.push((self.now_ms + lag, Delivery::Presence(c, list.clone())));
            }
        }

        fn dispatch_effects(&mut self, idx: usize, effects: Vec<RoomEffect>) {
            let lag = self.peers[idx].lag_ms;
            for fx in effects {
                match fx {
                    RoomEffect::Send(msg) => {
                        self.queue.push((self.now_ms + lag, Delivery::ServerBroadcast(idx, msg)));
                    }
                    RoomEffect::Track(p) => {
                        self.queue.push((self.now_ms + lag, Delivery::ServerTrack(idx, p)));
                    }
                    RoomEffect::Reconnect => {
                        self.queue.push((self.now_ms + lag * 2.0, Delivery::Joined(idx)));
                    }
                    RoomEffect::Close => {
                        self.queue.push((self.now_ms + lag, Delivery::ServerClose(idx)));
                    }
                    RoomEffect::Joined | RoomEffect::JoinFailed(_) => {}
                }
            }
        }

        fn apply_follower_cmds(&mut self, idx: usize, cmds: Vec<FollowerCommand>) {
            for cmd in cmds {
                match cmd {
                    FollowerCommand::Play => {
                        if let Some(m) = &mut self.peers[idx].media {
                            m.play(self.now_ms);
                        }
                    }
                    FollowerCommand::Pause => {
                        if let Some(m) = &mut self.peers[idx].media {
                            m.pause(self.now_ms);
                        }
                    }
                    FollowerCommand::Seek(t) => {
                        let peer = &mut self.peers[idx];
                        if let Some(m) = &mut peer.media {
                            m.seek(t, self.now_ms);
                            let snap = m.snapshot(self.now_ms);
                            let room_pb = peer.room.state().and_then(|s| s.playback.as_ref());
                            if let Some(f) = &mut peer.follower {
                                f.on_seeking(room_pb, &snap, self.now_ms);
                            }
                        }
                    }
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

        fn user_pause(&mut self, idx: usize) {
            if let Some(m) = &mut self.peers[idx].media {
                m.pause(self.now_ms);
            }
        }

        fn user_play(&mut self, idx: usize) {
            if let Some(m) = &mut self.peers[idx].media {
                m.play(self.now_ms);
            }
        }

        fn user_seek(&mut self, idx: usize, delta: f64) {
            let target = self.peers[idx].media.as_mut().unwrap().current_time(self.now_ms) + delta;
            self.peers[idx].media.as_mut().unwrap().seek(target, self.now_ms);
            let snap = self.peers[idx].media.as_mut().unwrap().snapshot(self.now_ms);
            let room_pb = self.peers[idx].room.state().and_then(|s| s.playback.clone());
            if let Some(f) = &mut self.peers[idx].follower {
                f.on_seeking(room_pb.as_ref(), &snap, self.now_ms);
            }
        }

        fn step(&mut self, dt_ms: f64) {
            let target = self.now_ms + dt_ms;
            while self.now_ms < target {
                self.now_ms = (self.now_ms + 50.0).min(target);
                // 1. Deliver due network events
                let mut ready = Vec::new();
                let mut rest = Vec::new();
                for item in self.queue.drain(..) {
                    if item.0 <= self.now_ms {
                        ready.push(item);
                    } else {
                        rest.push(item);
                    }
                }
                self.queue = rest;
                for (_, ev) in ready {
                    match ev {
                        Delivery::Joined(idx) => {
                            let fx = self.peers[idx].room.handle_connection(ConnectionEvent::Joined, None, self.now_ms);
                            self.dispatch_effects(idx, fx);
                        }
                        Delivery::ServerBroadcast(idx, msg) => {
                            let id = self.peers[idx].id.clone();
                            if !self.drop_messages.contains(&id) {
                                let clients: Vec<usize> = self.connected.iter().copied().collect();
                                for c in clients {
                                    let lag = self.peers[c].lag_ms;
                                    self.queue.push((self.now_ms + lag, Delivery::Broadcast(c, msg.clone())));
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
                            self.lose_presence(&id);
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

                // 2. Deliver media events
                for idx in 0..self.peers.len() {
                    let mut due_media = Vec::new();
                    if let Some(m) = &mut self.peers[idx].media {
                        let mut keep = Vec::new();
                        for ev in m.pending_events.drain(..) {
                            if ev.0 <= self.now_ms {
                                due_media.push(ev.1);
                            } else {
                                keep.push(ev);
                            }
                        }
                        m.pending_events = keep;
                    }
                    for ev in due_media {
                        match ev {
                            MediaEvent::FinishLoad => {
                                let extra = self.peers[idx].media.as_ref().is_some_and(|m| m.extra_start_report);
                                if let Some(m) = &mut self.peers[idx].media {
                                    m.settle(self.now_ms);
                                    m.buffering = false;
                                    m.playing = true;
                                    m.started = true;
                                    if extra {
                                        m.pending_events.push((self.now_ms + 100.0, MediaEvent::Report(true)));
                                    }
                                }
                                let fx = self.peers[idx].room.set_waiting(false, self.now_ms);
                                self.dispatch_effects(idx, fx);
                                if let Some(snap) = self.peers[idx].media.as_mut().map(|m| m.snapshot(self.now_ms)) {
                                    let pb = self.peers[idx].room.state().and_then(|s| s.playback.clone());
                                    if let Some(f) = &mut self.peers[idx].follower {
                                        let cmds = f.tick(pb.as_ref(), &snap, self.now_ms);
                                        self.apply_follower_cmds(idx, cmds);
                                    }
                                }
                            }
                            MediaEvent::FinishSeek => {
                                if let Some(m) = &mut self.peers[idx].media {
                                    m.settle(self.now_ms);
                                    m.buffering = false;
                                }
                            }
                            MediaEvent::Report(playing) => {
                                let changed = if let Some(m) = &mut self.peers[idx].media {
                                    m.settle(self.now_ms);
                                    if m.playing == playing {
                                        false
                                    } else {
                                        m.playing = playing;
                                        true
                                    }
                                } else {
                                    false
                                };
                                if changed {
                                    let snap = self.peers[idx].media.as_mut().unwrap().snapshot(self.now_ms);
                                    let pb = self.peers[idx].room.state().and_then(|s| s.playback.clone());
                                    let act = self.peers[idx]
                                        .follower
                                        .as_mut()
                                        .and_then(|f| f.on_play_pause(pb.as_ref(), &snap, self.now_ms));
                                    if let Some(cmd) = act {
                                        self.apply_follower_cmds(idx, vec![cmd]);
                                    }
                                }
                            }
                        }
                    }
                }

                // 3. Tick rooms & followers
                for idx in 0..self.peers.len() {
                    let fx = self.peers[idx].room.tick(self.now_ms, self.now_ms);
                    self.dispatch_effects(idx, fx);
                    if self.now_ms >= self.peers[idx].next_follow_at {
                        self.peers[idx].next_follow_at += FOLLOW_MS as f64;
                        if let Some(snap) = self.peers[idx].media.as_mut().map(|m| m.snapshot(self.now_ms)) {
                            let pb = self.peers[idx].room.state().and_then(|s| s.playback.clone());
                            if let Some(f) = &mut self.peers[idx].follower {
                                let cmds = f.tick(pb.as_ref(), &snap, self.now_ms);
                                self.apply_follower_cmds(idx, cmds);
                            }
                        }
                    }
                }
            }
        }

        fn status_of(&self, viewer: usize, member_id: &str) -> &'static str {
            let Some(st) = self.peers[viewer].room.state() else {
                return "gone";
            };
            match st.members.iter().find(|m| m.id() == member_id) {
                Some(m) => member_status(m, st.playback.as_ref()).as_str(),
                None => "gone",
            }
        }
    }

    fn party_of_two(skew_b: f64, lag_b: f64, seek_b: f64, pause_first: bool) -> (SimWorld, usize, usize) {
        let mut sim = SimWorld::new();
        let a = sim.add_peer("member-1", 55.0);
        let b = sim.add_peer("member-2", 80.0);
        sim.watch(a, 100.0, 1.0, 60.0, 400.0);
        sim.step(2000.0);
        let pos = sim.peers[a].media.as_mut().unwrap().current_time(sim.now_ms);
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
            sim.user_pause(a);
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
            let room_playing = !sim.peers[a].room.state().unwrap().playback.as_ref().unwrap().timeline.paused;
            let media_playing = sim.peers[a].media.as_ref().unwrap().playing;
            if room_playing || media_playing {
                ever_played_a = true;
            }
        }
        assert!(!ever_played_a);
        assert!(sim.peers[b].room.state().unwrap().playback.as_ref().unwrap().timeline.paused);
        assert!(!sim.peers[a].media.as_ref().unwrap().playing);
        assert!(!sim.peers[b].media.as_ref().unwrap().playing);
        let ta = sim.peers[a].media.as_mut().unwrap().current_time(sim.now_ms);
        let tb = sim.peers[b].media.as_mut().unwrap().current_time(sim.now_ms);
        assert!((ta - tb).abs() < 0.5, "ta={ta} tb={tb}");
        assert_eq!(sim.status_of(a, "member-2"), "Paused");
        assert_eq!(sim.status_of(b, "member-1"), "Paused");
    }

    #[test]
    fn ten_minutes_of_play_with_pauses_and_seeks_keeps_drifting_players_within_one_second() {
        let (mut sim, a, b) = party_of_two(1.01, 120.0, 900.0, false);
        sim.peers[a].media.as_mut().unwrap().skew = 0.998;
        sim.step(10_000.0);
        let mut worst = 0.0_f64;
        let mut quiet_until = 0_u32;
        for s in 1..=600_u32 {
            match s {
                60 => {
                    sim.user_pause(a);
                    quiet_until = s + 6;
                }
                70 => {
                    sim.user_play(b);
                    quiet_until = s + 6;
                }
                150 => {
                    sim.user_seek(b, 300.0);
                    quiet_until = s + 6;
                }
                260 => {
                    sim.user_pause(b);
                    quiet_until = s + 6;
                }
                275 => {
                    sim.user_play(a);
                    quiet_until = s + 6;
                }
                380 => {
                    sim.user_seek(a, -120.0);
                    quiet_until = s + 6;
                }
                470 => {
                    sim.user_pause(b);
                    quiet_until = s + 6;
                }
                480 => {
                    sim.user_play(a);
                    quiet_until = s + 6;
                }
                _ => {}
            }
            sim.step(1000.0);
            if s > quiet_until {
                let ta = sim.peers[a].media.as_mut().unwrap().current_time(sim.now_ms);
                let tb = sim.peers[b].media.as_mut().unwrap().current_time(sim.now_ms);
                worst = worst.max((ta - tb).abs());
            }
        }
        assert!(worst < 1.0, "worst drift was {worst}s");
        let ta = sim.peers[a].media.as_mut().unwrap().current_time(sim.now_ms);
        let tb = sim.peers[b].media.as_mut().unwrap().current_time(sim.now_ms);
        assert!((ta - tb).abs() < 0.65, "final diff was {}", (ta - tb).abs());
    }

    #[test]
    fn dropped_pause_message_heals_instead_of_splitting_timelines() {
        let (mut sim, a, b) = party_of_two(1.0, 60.0, 400.0, false);
        sim.step(5000.0);
        sim.drop_messages.insert("member-2".into());
        sim.user_pause(b);
        sim.step(300.0);
        sim.drop_messages.clear();
        sim.step(15_000.0);
        assert!(sim.peers[b].room.state().unwrap().playback.as_ref().unwrap().timeline.paused);
        assert!(!sim.peers[a].media.as_ref().unwrap().playing);
        assert!(!sim.peers[b].media.as_ref().unwrap().playing);
        let ta = sim.peers[a].media.as_mut().unwrap().current_time(sim.now_ms);
        let tb = sim.peers[b].media.as_mut().unwrap().current_time(sim.now_ms);
        assert!((ta - tb).abs() < 0.5);
    }

    #[test]
    fn leaving_player_is_away_even_when_server_drops_presence() {
        let (mut sim, a, b) = party_of_two(1.0, 60.0, 400.0, false);
        sim.step(5000.0);
        assert_eq!(sim.status_of(a, "member-2"), "Watching");
        sim.stop_watching(b);
        sim.step(SETTLE_MS + 1000.0);
        assert_eq!(sim.status_of(a, "member-2"), "Away");
        assert_eq!(sim.status_of(b, "member-2"), "Away");

        sim.lose_presence("member-2");
        let mut saw_left = false;
        for _ in 0..((GONE_MS * 3.0) as u32 / 100) {
            sim.step(100.0);
            if sim.peers[a].room.state().unwrap().notes.iter().any(|n| n.text == "left") {
                saw_left = true;
            }
        }
        assert!(!saw_left);
        assert_eq!(sim.status_of(a, "member-2"), "Away");
        let ids_a: Vec<&str> = sim.peers[a].room.state().unwrap().members.iter().map(|m| m.id()).collect();
        let ids_b: Vec<&str> = sim.peers[b].room.state().unwrap().members.iter().map(|m| m.id()).collect();
        assert_eq!(ids_a, ids_b);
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
