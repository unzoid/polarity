//! Deterministic virtual-time transport, players, edge worker, and room chaos suite.
//! Run with: `cargo test -p polar-party --test chaos_sim -- --nocapture`
use std::collections::{BTreeMap, VecDeque};

use polar_party::*;
use serde_json::{json, Value};

const TICK: u64 = 50;
const WALL: f64 = 1_700_000_000_000.0;

fn media(id: &str) -> PartyMedia {
    PartyMedia {
        kind: "series".into(),
        meta_id: "series".into(),
        video_id: id.into(),
        label: None,
        hint: None,
        url: None,
    }
}

fn id(i: usize) -> String {
    format!("p{i}")
}

struct Rng(u64);

impl Rng {
    fn draw(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

#[derive(Clone, Copy)]
struct Link {
    up_min: u64,
    up_max: u64,
    down_min: u64,
    down_max: u64,
    loss: u64,
    duplicate: u64,
    alternate_bias: bool,
}

const NORMAL: Link =
    Link { up_min: 20, up_max: 95, down_min: 20, down_max: 95, loss: 0, duplicate: 0, alternate_bias: true };
const ROUGH: Link =
    Link { up_min: 20, up_max: 900, down_min: 20, down_max: 900, loss: 12, duplicate: 18, alternate_bias: true };
const FAR: Link =
    Link { up_min: 500, up_max: 2000, down_min: 500, down_max: 2000, loss: 15, duplicate: 20, alternate_bias: true };
const ASYM_DOWN: Link =
    Link { up_min: 30, up_max: 50, down_min: 1400, down_max: 1600, loss: 8, duplicate: 10, alternate_bias: false };
const ASYM_UP: Link =
    Link { up_min: 1400, up_max: 1600, down_min: 30, down_max: 50, loss: 8, duplicate: 10, alternate_bias: false };

#[derive(Clone)]
enum Packet {
    Broadcast(Value),
    Presence(Vec<PartyPresence>),
    Track(PartyPresence),
    Join,
}

struct Landing {
    at: u64,
    pos: f64,
    snapped: f64,
    local: bool,
}

// Peak over every sliding minute, so a long quiet tail cannot conceal a burst.
#[derive(Default)]
struct Window {
    events: VecDeque<u64>,
    peak: usize,
}

impl Window {
    fn record(&mut self, now: u64) {
        while self.events.front().is_some_and(|t| now - *t >= 60_000) {
            self.events.pop_front();
        }
        self.events.push_back(now);
        self.peak = self.peak.max(self.events.len());
    }
}

struct Player {
    engine: EngineSnapshot,
    follower: PartyFollower,
    seek: Option<Landing>,
    toggle: Option<(u64, bool)>,
    loading_until: Option<(u64, String)>,
    load_ms: u64,
    throughput: f64,
    reserve: f64,
    exhausted: bool,
    gop: f64,
    exact_seek: bool,
    speed: f64,
    seeks: Window,
    rates: Window,
    stalls: usize,
    cold: usize,
    viewer_edits: usize,
    viewer_intent: bool,
}

impl Player {
    fn new(i: usize, slow: bool) -> Self {
        let throughput = if slow {
            match i % 3 {
                0 => 0.5,
                1 => 0.6,
                _ => 0.8,
            }
        } else {
            3.0
        };
        Self {
            engine: EngineSnapshot {
                current_time: 0.0,
                duration: 3600.0,
                paused: false,
                ended: false,
                playback_rate: 1.0,
                started: false,
                buffering: false,
            },
            follower: PartyFollower::new("one"),
            seek: None,
            toggle: None,
            loading_until: None,
            load_ms: if slow { 2_500 } else { 400 },
            throughput,
            reserve: 2.5,
            exhausted: false,
            // 6.0s, 8.0s, and 10.0s keyframe intervals applied to ALL peers (healthy & slow).
            gop: 6.0 + (i % 3) as f64 * 2.0,
            exact_seek: false,
            speed: 1.0 + ((i as i32 % 5) - 2) as f64 * 0.0007,
            seeks: Window::default(),
            rates: Window::default(),
            stalls: 0,
            cold: 0,
            viewer_edits: 0,
            viewer_intent: false,
        }
    }

    fn slow(&self) -> bool {
        self.throughput < 1.0
    }

    fn load(&mut self, pb: &Playback, peer_now: u64) {
        self.follower = PartyFollower::new(&pb.timeline.media.video_id);
        self.engine.current_time = pb.expected_position(peer_now as f64);
        self.engine.paused = pb.timeline.paused || pb.timeline.held;
        self.engine.started = true;
        self.engine.buffering = false;
        self.engine.ended = false;
        self.engine.playback_rate = 1.0;
        self.seek = None;
        self.toggle = None;
        self.loading_until = None;
        self.exhausted = false;
        self.reserve = 2.5;
    }

    fn seek_to(&mut self, pb: &Playback, pos: f64, now: u64, peer_now: u64, local: bool) {
        assert!(pos.is_finite() && (0.0..=self.engine.duration).contains(&pos));
        let cold = self.slow() && (pos - self.engine.current_time).abs() > self.reserve;
        let snapped = (pos / self.gop).floor() * self.gop;
        self.cold += usize::from(cold);
        if !local {
            self.seeks.record(now);
        }
        self.engine.buffering = true;
        self.engine.ended = false;
        self.viewer_intent |= local;
        // Decoders report the keyframe before the seek completes. The actual
        // engine snapshot stays at its pre-seek time until the cache fills.
        let callback = EngineSnapshot { current_time: if local { pos } else { snapped }, ..self.engine };
        self.follower.on_seeking(Some(pb), &callback, peer_now as f64);
        self.seek = Some(Landing { at: now + if cold { 10_000 } else { 300 }, pos, snapped, local });
    }

    fn advance(&mut self, pb: &Playback, i: usize, now: u64, peer_now: u64, dt: f64) {
        if self.toggle.is_some_and(|(at, _)| at <= now) {
            let (_, paused) = self.toggle.take().unwrap();
            self.engine.paused = paused;
            let act = self.follower.on_play_pause(Some(pb), &self.engine, peer_now as f64);
            assert!(act.is_none(), "play/pause echo at {now} from {i}: {act:?}");
        }
        if self.seek.as_ref().is_some_and(|seek| seek.at <= now) {
            let seek = self.seek.take().unwrap();
            // Apply keyframe snapping to healthy peers as well as slow peers on follower seeks.
            self.engine.current_time = if !seek.local && !self.exact_seek { seek.snapped } else { seek.pos };
            self.engine.buffering = false;
            self.exhausted = false;
            self.reserve = if self.slow() { 2.6 } else { 15.0 };
            // A second callback arrives after a cold seek, well outside ECHO_MS.
            self.follower.on_seeking(Some(pb), &self.engine, peer_now as f64);
        }
        if self.seek.is_some() {
            return;
        }
        self.reserve = (self.reserve + dt * self.throughput).min(20.0);
        if self.exhausted && self.reserve >= if self.throughput < 0.7 { 2.8 } else { 1.8 } {
            self.exhausted = false;
            self.engine.buffering = false;
        }
        if !self.engine.paused && !self.engine.buffering && !self.engine.ended {
            let played = (self.engine.playback_rate * dt * self.speed).min(self.reserve);
            self.engine.current_time += played;
            self.reserve -= played;
            if self.engine.current_time >= self.engine.duration {
                self.engine.current_time = self.engine.duration;
                self.engine.ended = true;
                self.engine.paused = true;
            } else if self.reserve <= 0.001 {
                self.stalls += 1;
                self.exhausted = true;
                self.engine.buffering = true;
            }
        }
    }
}

struct Peer {
    room: PartyRoom,
    player: Player,
    link: Link,
    skew: f64,
    blackout: u64,
    wake: u64,
    /// When `Some((start, end))`, simulates real OS sleep where monotonic `now_ms` freezes
    /// while `wall_ms` continues advancing.
    os_sleep: Option<(u64, u64)>,
    mono_offset: u64,
    active: bool,
    reconnects: usize,
    joined: bool,
    last_position: u64,
    last_buffering: bool,
}

#[derive(Default)]
struct Metrics {
    drift: Vec<f64>,
    frozen: usize,
    playing: usize,
    max_seeks: usize,
    max_rates: usize,
    states: usize,
    drops: usize,
    copies: usize,
}

impl Metrics {
    fn check(&mut self, name: &str, max_drift: f64, freeze_percent: f64, seeks: usize, rates: usize) {
        assert!(self.drift.len() > 100 && self.playing > 0);
        self.drift.sort_by(f64::total_cmp);
        let p95 = self.drift[self.drift.len() * 95 / 100];
        let freeze = 100.0 * self.frozen as f64 / self.playing as f64;
        println!(
            "{name:15} {p95:7.3} {freeze:6.2} {:7} {:7} {:6} {:6} {:6}",
            self.max_seeks, self.max_rates, self.states, self.drops, self.copies
        );
        assert!(p95 <= max_drift, "{name} p95 {p95} > {max_drift}");
        assert!(freeze <= freeze_percent, "{name} freeze {freeze} > {freeze_percent}");
        assert!(self.max_seeks <= seeks, "{name} seeks/min {} > {seeks}", self.max_seeks);
        assert!(self.max_rates <= rates, "{name} rate changes/min {} > {rates}", self.max_rates);
    }
}

struct Sim {
    peers: Vec<Peer>,
    tracks: BTreeMap<String, PartyPresence>,
    queue: BTreeMap<u64, Vec<(usize, Packet)>>,
    rng: Rng,
    now: u64,
    metrics: Metrics,
    seed: u64,
    allow_join_fail: bool,
    join_failures: Vec<(usize, String)>,
}

impl Sim {
    fn new(n: usize, slow: usize, seed: u64, link: Link) -> Self {
        let peers = (0..n)
            .map(|i| Peer {
                room: PartyRoom::new(),
                player: Player::new(i, i >= n - slow),
                link,
                skew: if i.is_multiple_of(2) { -10_000.0 } else { 10_000.0 },
                blackout: 0,
                wake: 0,
                os_sleep: None,
                mono_offset: 0,
                active: false,
                reconnects: 0,
                joined: false,
                last_position: 0,
                last_buffering: false,
            })
            .collect();
        Self {
            peers,
            tracks: BTreeMap::new(),
            queue: BTreeMap::new(),
            rng: Rng(seed),
            now: 1000,
            metrics: Metrics::default(),
            seed,
            allow_join_fail: false,
            join_failures: Vec::new(),
        }
    }

    fn peer_now(&self, i: usize) -> u64 {
        self.now.saturating_sub(self.peers[i].mono_offset)
    }

    fn wall(&self, i: usize) -> f64 {
        WALL + self.now as f64 + self.peers[i].skew
    }

    fn is_sleeping(&self, i: usize) -> bool {
        let p = &self.peers[i];
        p.wake > self.now || p.os_sleep.is_some_and(|(_, end)| end > self.now)
    }

    fn start_os_sleep(&mut self, i: usize, duration_ms: u64) {
        self.peers[i].os_sleep = Some((self.now, self.now + duration_ms));
    }

    fn connect(&mut self, i: usize) {
        let now = self.peer_now(i) as f64;
        let wall = self.wall(i);
        let p = &mut self.peers[i];
        p.active = true;
        if i == 0 {
            p.room.start_party(Some("TEST42".into()), id(i), id(i), String::new(), media("one"), 0.0, false, now);
            // Enable wait: true (actual default!) alongside stall holds.
            p.room.set_rules(RulesPatch { wait: Some(true), stall: Some(true), ..Default::default() }, now, wall);
            p.joined = true;
        } else {
            p.room.join_party("TEST42", id(i), id(i), String::new(), now, wall).unwrap();
        }
        self.deliver(i, Packet::Join);
    }

    fn start(&mut self) {
        for i in 0..self.peers.len() {
            self.connect(i);
        }
    }

    fn delay(&mut self, i: usize, up: bool) -> u64 {
        let link = self.peers[i].link;
        let (min, max) = if up { (link.up_min, link.up_max) } else { (link.down_min, link.down_max) };
        let range = max.saturating_sub(min);
        let bias = if link.alternate_bias && up == i.is_multiple_of(2) { range / 3 } else { 0 };
        min + bias + self.rng.draw(range - bias + 1)
    }

    fn send(&mut self, i: usize, packet: Packet, up: u64) {
        let p = &self.peers[i];
        if !p.active || p.blackout > self.now || self.is_sleeping(i) {
            return;
        }
        let link = p.link;
        if self.rng.draw(100) < link.loss {
            self.metrics.drops += 1;
            return;
        }
        let delay = self.delay(i, false) + up;
        if self.rng.draw(100) < link.duplicate {
            self.metrics.copies += 1;
            self.queue.entry(self.now + delay + self.rng.draw(1200)).or_default().push((i, packet.clone()));
        }
        self.queue.entry(self.now + delay).or_default().push((i, packet));
    }

    fn dispatch(&mut self, i: usize, effects: Vec<RoomEffect>) {
        for fx in effects {
            match fx {
                RoomEffect::Send(msg) => {
                    self.metrics.states += usize::from(msg["t"] == "state");
                    if self.peers[i].blackout > self.now {
                        continue;
                    }
                    let up = self.delay(i, true);
                    for j in 0..self.peers.len() {
                        self.send(j, Packet::Broadcast(msg.clone()), up);
                    }
                }
                RoomEffect::Track(p) => {
                    let delay = self.delay(i, true);
                    if self.peers[i].blackout <= self.now && self.rng.draw(100) >= self.peers[i].link.loss {
                        self.queue.entry(self.now + delay).or_default().push((i, Packet::Track(p)));
                    }
                }
                RoomEffect::Reconnect => {
                    self.peers[i].reconnects += 1;
                    self.queue.entry(self.now + 600).or_default().push((i, Packet::Join));
                }
                RoomEffect::Joined => self.peers[i].joined = true,
                RoomEffect::Close => {
                    self.peers[i].active = false;
                    self.tracks.remove(&id(i));
                    self.presence();
                }
                RoomEffect::JoinFailed(msg) => {
                    if self.allow_join_fail {
                        self.join_failures.push((i, msg));
                    } else {
                        panic!("seed {} peer {i} join failed at {}: {msg}", self.seed, self.now);
                    }
                }
            }
        }
    }

    fn presence(&mut self) {
        let list = Packet::Presence(self.tracks.values().cloned().collect());
        for i in 0..self.peers.len() {
            self.send(i, list.clone(), 0);
        }
    }

    fn deliver(&mut self, i: usize, packet: Packet) {
        if !self.peers[i].active {
            return;
        }
        let now = self.peer_now(i) as f64;
        let wall = self.wall(i);
        if matches!(packet, Packet::Join) {
            let fx = self.peers[i].room.handle_connection(ConnectionEvent::Joined, None, now);
            self.dispatch(i, fx);
            self.send(i, Packet::Presence(self.tracks.values().cloned().collect()), 0);
            return;
        }
        if self.is_sleeping(i) || self.peers[i].blackout > self.now {
            return;
        }
        let fx = match packet {
            Packet::Track(p) => {
                let accept = self.tracks.get(&p.id).is_none_or(|old| {
                    p.joined_at > old.joined_at || (p.joined_at == old.joined_at && p.seq >= old.seq)
                });
                if accept {
                    self.tracks.insert(p.id.clone(), p);
                    self.presence();
                }
                return;
            }
            Packet::Broadcast(msg) => self.peers[i].room.handle_message(&msg, now, wall),
            Packet::Presence(list) => self.peers[i].room.handle_presence(list, now, wall),
            Packet::Join => unreachable!(),
        };
        self.dispatch(i, fx);
    }

    fn act(&mut self, i: usize, patch: ActPatch) {
        let wall = self.wall(i);
        let pnow = self.peer_now(i) as f64;
        let (ok, fx) = self.peers[i].room.party_act(patch, pnow, wall);
        assert!(ok, "seed {} actor {i} at {}", self.seed, self.now);
        self.dispatch(i, fx);
    }

    fn playback(&self, i: usize) -> &Playback {
        self.peers[i].room.state().unwrap().playback.as_ref().unwrap()
    }

    fn update_player(&mut self, i: usize, dt: f64) {
        let now = self.now;
        let pnow = self.peer_now(i);
        if !self.peers[i].joined {
            return;
        }
        let vid = self.peers[i].room.state().unwrap().playback.as_ref().unwrap().timeline.media.video_id.clone();
        let needs_load = !self.peers[i].player.engine.started || self.peers[i].player.follower.video_id() != vid;
        if needs_load {
            let load_ms = if i == 0 && !self.peers[i].player.engine.started { 0 } else { self.peers[i].player.load_ms };
            let loading_vid = self.peers[i].player.loading_until.as_ref().map(|(_, v)| v.as_str());
            if loading_vid != Some(vid.as_str()) {
                if load_ms == 0 {
                    let pb = self.peers[i].room.state().unwrap().playback.as_ref().unwrap().clone();
                    self.peers[i].player.load(&pb, pnow);
                    let fx = self.peers[i].room.set_waiting(false, pnow as f64);
                    self.dispatch(i, fx);
                } else {
                    self.peers[i].player.loading_until = Some((now + load_ms, vid.clone()));
                    self.peers[i].player.engine.buffering = true;
                    let fx = self.peers[i].room.set_waiting(true, pnow as f64);
                    self.dispatch(i, fx);
                    return;
                }
            }
            if let Some((until, _)) = &self.peers[i].player.loading_until {
                if now < *until {
                    return;
                }
                let pb = self.peers[i].room.state().unwrap().playback.as_ref().unwrap().clone();
                self.peers[i].player.load(&pb, pnow);
                let fx = self.peers[i].room.set_waiting(false, pnow as f64);
                self.dispatch(i, fx);
            }
        }
        let peer = &mut self.peers[i];
        let pb = peer.room.state().unwrap().playback.as_ref().unwrap();
        let player = &mut peer.player;
        player.advance(pb, i, now, pnow, dt);
        let buffering = player.engine.buffering;
        if peer.last_buffering != buffering || now - peer.last_position >= 2_000 {
            peer.last_position = now;
            peer.last_buffering = buffering;
            let mut fx = peer.room.report_position(
                player.follower.video_id(),
                player.engine.current_time,
                buffering || player.engine.paused,
                buffering,
                None,
            );
            fx.extend(peer.room.set_buffering(buffering, pnow as f64));
            self.dispatch(i, fx);
        }
        if !now.is_multiple_of(FOLLOW_MS) {
            return;
        }
        let peer = &mut self.peers[i];
        let pb = peer.room.state().unwrap().playback.as_ref().unwrap();
        let player = &mut peer.player;
        let cmds = player.follower.tick(Some(pb), &player.engine, pnow as f64);
        let mut edit = None;
        for cmd in cmds {
            match cmd {
                FollowerCommand::Seek(pos) => player.seek_to(pb, pos, now, pnow, false),
                FollowerCommand::SetRate(r) => {
                    assert!(r.is_finite() && (0.92..=1.08).contains(&r));
                    if (r - player.engine.playback_rate).abs() > 1e-6 {
                        player.rates.record(now);
                    }
                    player.engine.playback_rate = r;
                }
                FollowerCommand::Pause | FollowerCommand::Play => {
                    player.toggle = Some((now + 50 + self.rng.draw(400), matches!(cmd, FollowerCommand::Pause)));
                }
                FollowerCommand::Act { paused, position } => {
                    assert!(
                        std::mem::take(&mut player.viewer_intent),
                        "seed {} seek echo at {now} from {i}",
                        self.seed
                    );
                    assert!(!player.engine.buffering);
                    player.viewer_edits += 1;
                    edit = Some(ActPatch { paused, position, ..Default::default() });
                }
            }
        }
        if let Some(patch) = edit {
            self.act(i, patch);
        }
    }

    fn sample(&mut self) {
        let host = &self.peers[0].player.engine;
        let playing = !self.playback(0).timeline.paused && !host.ended;
        // Use the host engine as reference. Its own zero error would bias
        // small rooms, so only sample other healthy players.
        for i in 1..self.peers.len() {
            let peer = &self.peers[i];
            if !peer.joined || peer.player.slow() || !peer.player.engine.started || self.is_sleeping(i) {
                continue;
            }
            let e = &peer.player.engine;
            self.metrics.drift.push((e.current_time - host.current_time).abs());
            if playing {
                self.metrics.playing += 1;
                self.metrics.frozen += usize::from(e.paused || e.buffering || e.ended);
            }
        }
    }

    fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            let step = (TICK - self.now % TICK).min(end - self.now);
            self.now += step;
            for i in 0..self.peers.len() {
                if let Some((start, wake_at)) = self.peers[i].os_sleep {
                    if self.now >= wake_at {
                        self.peers[i].os_sleep = None;
                        self.peers[i].mono_offset += wake_at - start;
                    }
                }
            }
            while self.queue.first_key_value().is_some_and(|(&t, _)| t <= self.now) {
                for (i, p) in self.queue.pop_first().unwrap().1 {
                    self.deliver(i, p);
                }
            }
            for i in 0..self.peers.len() {
                if !self.peers[i].active || self.is_sleeping(i) {
                    continue;
                }
                if self.now.is_multiple_of(FOLLOW_MS) {
                    let wall = self.wall(i);
                    let pnow = self.peer_now(i) as f64;
                    let fx = self.peers[i].room.tick(pnow, wall);
                    self.dispatch(i, fx);
                }
                self.update_player(i, step as f64 / 1000.0);
            }
            if self.peers[0].active && self.now.is_multiple_of(FOLLOW_MS) {
                self.sample();
            }
        }
    }

    fn finish(mut self) -> Metrics {
        // If a peer just began a transient reconnect on the final ticks of a lossy run,
        // give the in-flight reconnect a short bounded settle window so we strictly distinguish
        // a genuine deadlock from a reconnect already in flight at t_end.
        let settling = self.peers.iter().any(|p| p.room.state().is_some_and(|s| s.status != PartyStatus::Live));
        if settling {
            self.run(2_500);
        }
        let end = self.playback(0).timeline.clone();
        for (i, peer) in self.peers.iter().enumerate() {
            let st = peer.room.state().unwrap();
            assert!(
                peer.joined && !st.knocking && st.status == PartyStatus::Live,
                "seed {} peer {i} deadlock at {}: joined={} knocking={} status={:?} host={:?} pb={} reconnects={}\nLOG:\n{}",
                self.seed,
                self.now,
                peer.joined,
                st.knocking,
                st.status,
                st.host_id,
                st.playback.is_some(),
                peer.reconnects,
                peer.room.party_log(&[])
            );
            assert_eq!(st.host_id.as_deref(), Some("p0"), "seed {} peer {i}", self.seed);
            let tl = &st.playback.as_ref().unwrap().timeline;
            assert_eq!(
                (tl.v, &tl.by, tl.paused, tl.held),
                (end.v, &end.by, end.paused, end.held),
                "seed {} peer {i}",
                self.seed
            );
            let player = &peer.player;
            self.metrics.max_seeks = self.metrics.max_seeks.max(player.seeks.peak);
            self.metrics.max_rates = self.metrics.max_rates.max(player.rates.peak);
        }
        self.metrics
    }
}

#[test]
fn continuous_room_metrics() {
    println!("scenario        p95(sec) freeze% seek/min rate/min states drops copies");
    let mut normal = Sim::new(6, 0, 1, NORMAL);
    normal.start();
    normal.run(120_000);
    normal.finish().check("normal-6", 0.65, 2.5, 1, 5);

    let mut slow = Sim::new(6, 2, 2, NORMAL);
    slow.start();
    slow.run(50_000);
    slow.act(0, ActPatch { position: Some(182.0), ..Default::default() });
    slow.run(190_000);
    for p in &slow.peers[4..] {
        assert!(p.player.stalls >= 3 && p.player.cold >= 1, "stalls {} cold {}", p.player.stalls, p.player.cold);
    }
    slow.finish().check("slow-6", 5.0, 15.0, 3, 10);

    let mut scrub = Sim::new(6, 0, 3, NORMAL);
    scrub.start();
    scrub.run(6000);
    for k in 0..25 {
        let pb = scrub.playback(1).clone();
        let pos = if k % 2 == 0 { 180.0 + k as f64 } else { 60.0 - k as f64 };
        let pnow = scrub.peer_now(1);
        scrub.peers[1].player.seek_to(&pb, pos, scrub.now, pnow, true);
        scrub.run(60);
    }
    scrub.run(65_000);
    assert_eq!(scrub.peers[1].player.viewer_edits, 1);
    assert!(scrub.playback(0).expected_position(scrub.now as f64) > 250.0);
    scrub.finish().check("scrub-25", 7.0, 6.0, 3, 10);

    let mut spam = Sim::new(6, 0, 4, NORMAL);
    spam.start();
    spam.run(5000);
    for k in 0..24 {
        spam.act(1 + k % 3, ActPatch { paused: Some(k % 2 == 0), ..Default::default() });
        if k % 4 == 0 {
            spam.act(4, ActPatch { paused: Some(false), ..Default::default() });
        }
        spam.run(100);
    }
    spam.act(0, ActPatch { paused: Some(false), ..Default::default() });
    spam.run(90_000);
    spam.finish().check("toggle-6", 5.0, 5.0, 4, 12);

    let mut far = Sim::new(8, 0, 5, FAR);
    for i in 0..5 {
        far.connect(i);
    }
    far.run(15_000);
    // Sequential late-joiners arriving while wait: true is active.
    far.connect(5);
    far.run(10_000);
    far.connect(6);
    far.run(10_000);
    far.connect(7);
    for _ in 0..20 {
        for i in 1..8 {
            far.dispatch(i, vec![RoomEffect::Send(json!({"t":"hello","from":id(i)}))]);
        }
        far.run(50);
    }
    far.run(80_000);
    assert!(far.metrics.states < 80, "Hello burst {} states", far.metrics.states);
    far.finish().check("late-8", 6.0, 6.0, 4, 10);

    // Same FAR 8-peer + sequential late-joiners + wait:true scenario with exact-seek healthy
    // players (isolates protocol/clock/lag convergence from 6-10s keyframe-only snap floor).
    let mut far_exact = Sim::new(8, 0, 5, FAR);
    for p in &mut far_exact.peers {
        p.player.exact_seek = true;
    }
    for i in 0..5 {
        far_exact.connect(i);
    }
    far_exact.run(15_000);
    far_exact.connect(5);
    far_exact.run(10_000);
    far_exact.connect(6);
    far_exact.run(10_000);
    far_exact.connect(7);
    for _ in 0..20 {
        for i in 1..8 {
            far_exact.dispatch(i, vec![RoomEffect::Send(json!({"t":"hello","from":id(i)}))]);
        }
        far_exact.run(50);
    }
    far_exact.run(80_000);
    assert!(far_exact.metrics.states < 80, "Hello burst {} states", far_exact.metrics.states);
    far_exact.finish().check("late-8-exact", 1.1, 6.0, 4, 10);

    let mut wake = Sim::new(6, 0, 6, ROUGH);
    for p in &mut wake.peers {
        p.player.exact_seek = true;
    }
    wake.start();
    wake.run(20_000);
    wake.peers[2].wake = wake.now + 60_000;
    wake.peers[3].blackout = wake.now + 5000;
    wake.peers[4].skew += 60_000.0;
    wake.peers[5].skew -= 60_000.0;
    wake.run(61_000);
    let InboundFrame::JoinError { setup, message } =
        decode_frame(r#"{"topic":"channel","event":"phx_error","join_ref":"7","payload":{}}"#, "channel", Some(7))
            .unwrap()
    else {
        panic!()
    };
    let fx = wake.peers[3].room.handle_connection(ConnectionEvent::Error { setup }, Some(&message), wake.now as f64);
    wake.dispatch(3, fx);
    wake.run(50_000);
    assert!(wake.peers[3].reconnects > 0);
    wake.finish().check("wake-error", 1.4, 8.0, 3, 10);

    let mut episode = Sim::new(6, 1, 7, NORMAL);
    episode.start();
    episode.run(10_000);
    episode.act(0, ActPatch { position: Some(95.0), ..Default::default() });
    episode.run(1500);
    assert!(episode.peers[5].player.engine.buffering);
    episode.act(0, ActPatch { media: Some(media("two")), ..Default::default() });
    assert_eq!(episode.playback(0).timeline.position, 0.0);
    for p in &mut episode.peers {
        p.player.engine.duration = 19.0;
    }
    episode.run(25_000);
    assert!(episode.peers[1].player.engine.ended);
    episode.act(0, ActPatch { position: Some(3.0), ..Default::default() });
    episode.run(5000);
    assert!(episode.peers.iter().take(5).all(|p| !p.player.engine.ended && p.player.engine.current_time < 10.0));
    episode.run(50_000);
    episode.finish().check("episode-EOF", 3.5, 22.0, 6, 12);
}

#[test]
fn wait_true_sequential_late_joiners_and_episode_switches_respect_budget() {
    let mut s = Sim::new(6, 2, 19, NORMAL);
    // Slow peers take 20s to load each episode, and the room waits for them at its start.
    for p in &mut s.peers[4..] {
        p.player.load_ms = 20_000;
    }
    for i in 0..3 {
        s.connect(i);
    }
    s.run(12_000);
    // Sequential late-joiners arriving into a running movie must NOT re-hold the room.
    for i in 3..6 {
        s.connect(i);
        s.run(10_000);
        assert!(!s.playback(0).timeline.held, "late joiner {i} should not freeze a running movie at {}", s.now);
    }
    for ep in ["ep2", "ep3", "ep4"] {
        s.act(0, ActPatch { media: Some(media(ep)), ..Default::default() });
        s.run(18_000);
        assert!(s.playback(0).timeline.held, "{ep} must wait for who still loads");
        assert_eq!(s.playback(0).timeline.position, 0.0, "{ep} must wait at its beginning");
        s.run(7_000);
        assert!(!s.playback(0).timeline.held, "{ep} must begin once everybody has it");
    }
    s.run(20_000);
    let mut m = s.finish();
    m.check("wait-budget", 1.5, 60.0, 3, 8);
}

#[test]
fn guest_rebases_after_a_long_partition() {
    let mut s = Sim::new(2, 0, 42, NORMAL);
    s.start();
    s.run(6000);
    s.peers[1].blackout = s.now + 4000;
    for pos in 100..180 {
        s.act(1, ActPatch { position: Some(pos as f64), ..Default::default() });
        s.run(50);
    }
    s.act(1, ActPatch { position: Some(200.0), ..Default::default() });
    s.run(2000);
    assert_eq!(s.playback(1).timeline.v, s.playback(0).timeline.v);
    s.act(1, ActPatch { position: Some(55.0), ..Default::default() });
    s.run(1000);
    assert_eq!(s.playback(0).timeline.by, "p1");
    assert!((s.playback(0).expected_position(s.now as f64) - 56.0).abs() < 0.5);
    s.finish();
}

#[test]
fn reordered_admission_and_host_departure() {
    let mut s = Sim::new(3, 0, 88, NORMAL);
    s.connect(0);
    s.connect(1);
    s.run(5000);
    let fx = s.peers[0].room.set_rules(
        RulesPatch { approve: Some(true), locked: Some(true), ..Default::default() },
        6000.0,
        WALL,
    );
    s.dispatch(0, fx);
    s.run(500);
    s.connect(2);
    let tl = s.playback(0).timeline.clone();
    s.deliver(2, Packet::Broadcast(json!({"t":"state","from":"p0","tl":tl})));
    s.deliver(2, Packet::Presence(s.tracks.values().cloned().collect()));
    s.deliver(2, Packet::Broadcast(json!({"t":"admit","from":"p1","to":"p2"})));
    s.deliver(2, Packet::Broadcast(json!({"t":"refuse","from":"p1","to":"p2","why":"denied"})));
    assert!(s.peers[2].room.state().unwrap().knocking);
    let fx = s.peers[0].room.set_rules(RulesPatch { locked: Some(false), ..Default::default() }, 6500.0, WALL);
    s.dispatch(0, fx);
    s.run(4000);
    assert!(s.peers[2].room.state().unwrap().knocking);
    assert_eq!(s.peers[0].room.state().unwrap().knockers.len(), 1);
    let fx = s.peers[0].room.leave_party(s.now as f64);
    s.dispatch(0, fx);
    s.tracks.remove("p0");
    s.presence();
    s.run(3000);
    assert_eq!(s.peers[1].room.state().unwrap().host_id.as_deref(), Some("p1"));
    assert_eq!(s.peers[1].room.state().unwrap().rules.host.as_deref(), Some("p1"));
    let fx = s.peers[1].room.welcome("p2", s.now as f64, s.now as f64);
    s.dispatch(1, fx);
    s.run(2000);
    assert!(s.peers[2].joined);
}

#[test]
fn real_os_sleep_resyncs_playing_origin_and_host_transfer() {
    // Part 1: Guest suffers 60s real OS sleep (monotonic clock frozen, wall clock +60s).
    let mut s = Sim::new(4, 0, 101, NORMAL);
    s.start();
    s.run(15_000);
    s.start_os_sleep(2, 60_000);
    s.run(61_000);
    // Monotonic clock of p2 lagged 60s behind world clock; wake detection must resync origin.
    assert_eq!(s.peers[2].mono_offset, 60_000);
    s.run(20_000);
    let host_pos = s.playback(0).expected_position(s.peer_now(0) as f64);
    let p2_pos = s.playback(2).expected_position(s.peer_now(2) as f64);
    assert!((host_pos - p2_pos).abs() < 0.6, "real OS sleep origin desync: host={host_pos:.2} p2={p2_pos:.2}");
    // p2 has a 10s GOP so initial catch-up seek lands within <=10s; rate-nudge closes it smoothly.
    assert!(
        (s.peers[0].player.engine.current_time - s.peers[2].player.engine.current_time).abs() < 10.5,
        "p2 player did not seek after real OS sleep"
    );
    s.run(75_000);
    assert!(
        (s.peers[0].player.engine.current_time - s.peers[2].player.engine.current_time).abs() < 0.6,
        "p2 player did not converge after real OS sleep: host={:.2} p2={:.2}",
        s.peers[0].player.engine.current_time,
        s.peers[2].player.engine.current_time
    );
    s.finish();

    // Part 2: Host suffers 60s real OS sleep while successor mutates rules and transfers host.
    let mut s2 = Sim::new(5, 0, 102, NORMAL);
    s2.start();
    s2.run(10_000);
    let successor_id = s2.peers[0].room.state().unwrap().members[1].id().to_owned();
    let succ_idx = s2.peers.iter().position(|p| p.room.state().unwrap().me == successor_id).unwrap();
    let transfer_idx = (1..4).find(|&i| i != succ_idx).unwrap();
    let transfer_id = id(transfer_idx);
    s2.start_os_sleep(0, 60_000);
    s2.run(36_000);
    // Deterministic oldest remaining member should have taken over as host while p0 slept.
    assert_eq!(s2.peers[succ_idx].room.state().unwrap().host_id.as_deref(), Some(successor_id.as_str()));
    let s_now = s2.peer_now(succ_idx) as f64;
    let s_wall = s2.wall(succ_idx);
    let fx = s2.peers[succ_idx].room.set_rules(
        RulesPatch { control: Some(RoomControl::Host), locked: Some(true), approve: Some(true), ..Default::default() },
        s_now,
        s_wall,
    );
    s2.dispatch(succ_idx, fx);
    let fx = s2.peers[succ_idx].room.kick("p4", s_now + 50.0, s_wall + 50.0);
    s2.dispatch(succ_idx, fx);
    s2.run(2_000);
    // Transfer host to another active peer while p0 is still asleep!
    let s_now = s2.peer_now(succ_idx) as f64;
    let s_wall = s2.wall(succ_idx);
    let fx = s2.peers[succ_idx].room.make_host(&transfer_id, s_now, s_wall);
    s2.dispatch(succ_idx, fx);
    s2.run(30_000);
    // p0 has now woken up from real OS sleep; ZERO dual-host split-brain!
    let expected_rules = s2.peers[transfer_idx].room.state().unwrap().rules.clone();
    assert_eq!(expected_rules.host.as_deref(), Some(transfer_id.as_str()));
    assert_eq!(expected_rules.control, RoomControl::Host);
    assert!(expected_rules.locked && expected_rules.approve);
    assert!(expected_rules.out.iter().any(|id| id == "p4"));
    for i in [0, 1, 2, 3] {
        let st = s2.peers[i].room.state().unwrap();
        assert_eq!(st.host_id.as_deref(), Some(transfer_id.as_str()), "dual-host split-brain on peer {i}");
        assert_eq!(st.rules, expected_rules, "rules diverged on peer {i}");
    }
    assert!(s2.peers[4].room.state().is_none(), "kicked peer p4 should have exited");
}

#[test]
fn refused_revision_reuse_under_packet_loss_has_zero_split_brain() {
    // Part 1: Host sets Host-only control; p1 edits (v+1, p1) while p2 hasn't seen the rule yet
    // and accepts (v+1, p1). Host's initial refusal packet is DROPPED. Repairs must still heal
    // both p1 and p2 because host bumped authoritative v past tl.v.
    let mut host = PartyRoom::new();
    let mut p1 = PartyRoom::new();
    let mut p2 = PartyRoom::new();
    let (code, _) =
        host.start_party(Some("REF111".into()), "h".into(), "H".into(), "".into(), media("one"), 50.0, false, 0.0);
    host.handle_connection(ConnectionEvent::Joined, None, 0.0);
    p1.join_party(&code, "p1".into(), "P1".into(), "".into(), 0.0, WALL).unwrap();
    p1.handle_connection(ConnectionEvent::Joined, None, 0.0);
    p2.join_party(&code, "p2".into(), "P2".into(), "".into(), 0.0, WALL + 1.0).unwrap();
    p2.handle_connection(ConnectionEvent::Joined, None, 0.0);

    let list = vec![
        PartyPresence {
            id: "h".into(),
            name: "H".into(),
            avatar: "".into(),
            joined_at: 0.0,
            waiting: false,
            away: false,
            buffering: false,
            knock: false,
            seq: 1,
            who: None,
        },
        PartyPresence {
            id: "p1".into(),
            name: "P1".into(),
            avatar: "".into(),
            joined_at: WALL,
            waiting: false,
            away: false,
            buffering: false,
            knock: false,
            seq: 1,
            who: None,
        },
        PartyPresence {
            id: "p2".into(),
            name: "P2".into(),
            avatar: "".into(),
            joined_at: WALL + 1.0,
            waiting: false,
            away: false,
            buffering: false,
            knock: false,
            seq: 1,
            who: None,
        },
    ];
    for r in [&mut host, &mut p1, &mut p2] {
        r.handle_presence(list.clone(), 100.0, WALL + 100.0);
    }
    let init_tl = host.state().unwrap().playback.as_ref().unwrap().timeline.clone();
    for r in [&mut p1, &mut p2] {
        r.handle_message(&json!({"t": "admit", "from": "h", "to": r.state().unwrap().me}), 110.0, WALL + 110.0);
        r.handle_message(&json!({"t": "state", "from": "h", "tl": init_tl}), 120.0, WALL + 120.0);
    }
    // Host switches to Host-only control, but the Rules frame is dropped before reaching p1/p2.
    let _dropped_rules =
        host.set_rules(RulesPatch { control: Some(RoomControl::Host), ..Default::default() }, 500.0, WALL + 500.0);
    let base_v = host.state().unwrap().playback.as_ref().unwrap().timeline.v;

    // p1 (still believing Everyone mode) edits -> v = base_v + 1, by = "p1".
    let (ok, p1_fx) = p1.party_act(ActPatch { position: Some(200.0), ..Default::default() }, 1000.0, WALL + 1000.0);
    assert!(ok);
    let p1_msg = p1_fx
        .iter()
        .find_map(|fx| match fx {
            RoomEffect::Send(v) if v["t"] == "state" => Some(v.clone()),
            _ => None,
        })
        .unwrap();

    // p2 accepts p1's edit (still believes Everyone mode).
    p2.handle_message(&p1_msg, 1050.0, WALL + 1050.0);
    assert_eq!(p2.state().unwrap().playback.as_ref().unwrap().timeline.v, base_v + 1);
    assert_eq!(p2.state().unwrap().playback.as_ref().unwrap().timeline.by, "p1");

    // Host refuses p1's edit -> host MUST advance authoritative v to base_v + 2!
    let host_refusal_fx = host.handle_message(&p1_msg, 1050.0, WALL + 1050.0);
    assert!(host_refusal_fx
        .iter()
        .any(|fx| matches!(fx, RoomEffect::Send(v) if v["t"] == "state" && v.get("no").is_some())));
    assert!(host.state().unwrap().playback.as_ref().unwrap().timeline.v > base_v + 1);
    // Drop host_refusal_fx completely! Only deliver the 600ms repair from host.tick().
    let repair_fx = host.tick(1700.0, WALL + 1700.0);
    let repair_state = repair_fx
        .iter()
        .find_map(|fx| match fx {
            RoomEffect::Send(v) if v["t"] == "state" => Some(v.clone()),
            _ => None,
        })
        .expect("host must emit repair after advancing authoritative v on refusal");
    for r in [&mut p1, &mut p2] {
        r.handle_message(&repair_state, 1750.0, WALL + 1750.0);
    }
    let h_tl = &host.state().unwrap().playback.as_ref().unwrap().timeline;
    for r in [&p1, &p2] {
        let tl = &r.state().unwrap().playback.as_ref().unwrap().timeline;
        assert_eq!((tl.v, &tl.by), (h_tl.v, &h_tl.by), "peer split-brain after dropped refusal");
    }

    // Part 2: Huge-jump (> V_JUMP_MAX) refusal with dropped first refusal packet must NEVER
    // cause host to advance v into V_JUMP_MAX range and accidentally accept the stale edit!
    let host_v_before = host.state().unwrap().playback.as_ref().unwrap().timeline.v;
    let huge_tl = Timeline { v: host_v_before + 80, by: "p1".into(), position: 999.0, ..h_tl.clone() };
    let huge_msg = json!({"t": "state", "from": "p1", "tl": huge_tl});
    let _dropped_huge_refusal = host.handle_message(&huge_msg, 3000.0, WALL + 3000.0);
    assert_eq!(
        host.state().unwrap().playback.as_ref().unwrap().timeline.v,
        host_v_before,
        "huge-jump refusal must not inflate host v into V_JUMP_MAX range"
    );
    // Re-delivering huge_msg after a dropped refusal is STILL refused!
    let second_refusal = host.handle_message(&huge_msg, 4500.0, WALL + 4500.0);
    assert_eq!(host.state().unwrap().playback.as_ref().unwrap().timeline.by, "h");
    assert!(second_refusal
        .iter()
        .any(|fx| matches!(fx, RoomEffect::Send(v) if v["t"] == "state" && v.get("no").is_some())));
}

#[test]
fn dropped_refuse_denied_recovery_early_make_host_and_rejoin_without_bye() {
    // Part 1: Host denies knocker, initial Refuse(Denied) is dropped; host re-sends on duty.
    let mut s = Sim::new(3, 0, 201, NORMAL);
    s.allow_join_fail = true;
    s.connect(0);
    s.connect(1);
    s.run(4000);
    let (now0, wall0) = (s.now as f64, s.wall(0));
    let fx = s.peers[0].room.set_rules(RulesPatch { approve: Some(true), ..Default::default() }, now0, wall0);
    s.dispatch(0, fx);
    s.run(500);
    s.connect(2);
    s.run(1000);
    assert!(s.peers[2].room.state().unwrap().knocking);
    assert_eq!(s.peers[0].room.state().unwrap().knockers.len(), 1);
    // Deny p2, but DROP the returned Refuse(Denied) effects!
    let _dropped = s.peers[0].room.deny("p2", s.now as f64);
    assert!(s.peers[0].room.state().unwrap().knockers.is_empty());
    // Duty tick on host must re-send Refuse(Denied) while p2 stays in presence.
    s.run(4000);
    assert!(s.peers[2].room.state().is_none(), "denied knocker must exit after Refuse re-send");
    assert!(
        s.join_failures.iter().any(|(i, msg)| *i == 2 && msg.contains("didn't let you in")),
        "expected denied exit, got {:?}",
        s.join_failures
    );

    // Part 2: A host who takes long to answer must not cost the knocker their place, but a host who is gone does.
    let mut s2 = Sim::new(2, 0, 202, NORMAL);
    s2.allow_join_fail = true;
    s2.connect(0);
    s2.run(3000);
    let (now0, wall0) = (s2.now as f64, s2.wall(0));
    let fx = s2.peers[0].room.set_rules(RulesPatch { approve: Some(true), ..Default::default() }, now0, wall0);
    s2.dispatch(0, fx);
    s2.run(500);
    s2.connect(1);
    s2.run(120_000);
    assert!(s2.peers[1].room.state().is_some_and(|st| st.knocking), "the knock must wait for the host's answer");
    assert_eq!(s2.peers[0].room.state().unwrap().knockers.len(), 1);
    s2.peers[0].active = false;
    s2.tracks.remove("p0");
    s2.presence();
    s2.run(75_000);
    assert!(s2.peers[1].room.state().is_none(), "nobody is left to answer the knock");
    assert!(s2.join_failures.iter().any(|(i, _)| *i == 1));

    // Part 3: early_rules from non-oldest make_host host isn't discarded, and reused peer ID without Bye
    // is not trapped by stale known.seq / PresenceTracker.seq AND clears stale positions.
    let mut guest = PartyRoom::new();
    guest.join_party("HOST22", "me".into(), "Me".into(), "".into(), 0.0, WALL).unwrap();
    guest.handle_connection(ConnectionEvent::Joined, None, 0.0);
    let made_host_rules = RoomRules { host: Some("p2".into()), v: 4, control: RoomControl::Host, ..Default::default() };
    // Newcomer hears rules from non-oldest host p2 BEFORE presence arrives.
    guest.handle_message(&json!({"t": "rules", "from": "p2", "rules": made_host_rules}), 50.0, WALL + 50.0);
    guest.handle_presence(
        vec![
            PartyPresence {
                id: "p1".into(),
                name: "P1".into(),
                avatar: "".into(),
                joined_at: 10.0,
                waiting: false,
                away: false,
                buffering: false,
                knock: false,
                seq: 1,
                who: None,
            },
            PartyPresence {
                id: "p2".into(),
                name: "P2".into(),
                avatar: "".into(),
                joined_at: 20.0,
                waiting: false,
                away: false,
                buffering: false,
                knock: false,
                seq: 9,
                who: None,
            },
        ],
        100.0,
        WALL + 100.0,
    );
    assert_eq!(guest.state().unwrap().host_id.as_deref(), Some("p2"));
    assert_eq!(guest.state().unwrap().rules, made_host_rules);

    // Populate a stale position for p2, then simulate p2 rejoining with same ID, newer joinedAt, seq=1 (NO Bye!).
    let mut tracker = PresenceTracker::default();
    let p_old = json!({
        "p2": { "metas": [{ "id": "p2", "name": "P2", "avatar": "", "joinedAt": 20.0, "waiting": false, "seq": 9, "phx_ref": "old" }] }
    });
    let _ = tracker.apply_state(p_old.as_object().unwrap());
    let mut room = PartyRoom::new();
    room.start_party(Some("REJOIN".into()), "h".into(), "H".into(), "".into(), media("one"), 100.0, false, 0.0);
    room.handle_connection(ConnectionEvent::Joined, None, 0.0);
    room.handle_presence(tracker.members(), 100.0, WALL + 100.0);
    room.handle_message(
        &json!({"t": "at", "from": "p2", "videoId": "one", "position": 10.0, "paused": false, "lag": 0.05}),
        200.0,
        WALL + 200.0,
    );
    assert!(room.state().unwrap().positions.contains_key("p2"));
    // p2 rejoins via presence_diff WITHOUT Bye or leave diff: newer joinedAt=5000.0, restarted seq=1, waiting=true.
    let diff_join = json!({
        "p2": { "metas": [{ "id": "p2", "name": "P2", "avatar": "", "joinedAt": 5000.0, "waiting": true, "seq": 1, "phx_ref": "new" }] }
    });
    let members = tracker.apply_diff(diff_join.as_object().unwrap(), &serde_json::Map::new());
    let p2_tracked = members.iter().find(|m| m.id == "p2").unwrap();
    assert_eq!(p2_tracked.seq, 1, "PresenceTracker must prefer newer joinedAt over stale higher seq");
    assert!(p2_tracked.waiting);
    room.handle_presence(members, 5000.0, WALL + 5000.0);
    let p2_member = room.state().unwrap().members.iter().find(|m| m.id() == "p2").unwrap();
    assert_eq!(p2_member.presence.seq, 1, "PartyRoom known.seq must not trap rejoined peer");
    assert!(p2_member.presence.waiting);
    assert!(
        !room.state().unwrap().positions.contains_key("p2"),
        "stale positions counter must be cleared on peer rejoin without Bye"
    );
}

#[test]
fn seeded_fuzz_150_with_slow_and_asymmetric_links() {
    let mut worst = Metrics::default();
    for seed in 1..=150u64 {
        let n = 3 + (seed as usize % 6); // 3..8 peers
        let slow = 1 + (seed as usize % 2); // always slow > 0 (includes 0.5x permanent download peers!)
        let base_link = Link { loss: 5 + seed % 16, ..ROUGH };
        let mut s = Sim::new(n, slow, seed * 1777, base_link);
        // Inject extreme asymmetric links (40ms up / 1500ms down and 1500ms up / 40ms down) on healthy peers.
        if seed % 3 == 0 && n >= 4 {
            s.peers[1].link = ASYM_DOWN;
        } else if seed % 3 == 1 && n >= 4 {
            s.peers[1].link = ASYM_UP;
        }
        s.start();
        s.run(23_000);
        let victim = 1 + s.rng.draw((n - 1) as u64) as usize;
        if seed % 5 == 0 {
            // Exercise real OS sleep inside randomized fuzz too!
            s.start_os_sleep(victim, 25_000);
        } else {
            s.peers[victim].blackout = s.now + 3000 + s.rng.draw(3001);
            s.peers[victim].skew += if seed % 2 == 0 { 60_000.0 } else { -60_000.0 };
        }
        s.run(7000);
        let target = 60.0 + s.rng.draw(120) as f64;
        s.act(0, ActPatch { position: Some(target), ..Default::default() });
        s.run(90_000);
        // Zero deadlocks, zero split-brains, zero echo hijacks enforced inside `finish()` & `update_player()`.
        let mut m = s.finish();
        m.drift.sort_by(f64::total_cmp);
        let p95 = m.drift[m.drift.len() * 95 / 100];
        let p50 = m.drift[m.drift.len() / 2];
        if p95 >= 10.0 {
            println!(
                "  outlier seed {seed}: n={n} slow={slow} victim={victim} sleep={} p50={p50:.2} p95={p95:.2} seeks={} rates={}",
                seed % 5 == 0,
                m.max_seeks,
                m.max_rates
            );
        }
        assert!(p50 < 5.5, "seed {seed} p50 {p50}");
        assert!(m.frozen * 5 <= m.playing * 2, "seed {seed} freeze {} / {}", m.frozen, m.playing);
        worst.drift.extend(m.drift);
        worst.playing += m.playing;
        worst.frozen += m.frozen;
        worst.max_seeks = worst.max_seeks.max(m.max_seeks);
        worst.max_rates = worst.max_rates.max(m.max_rates);
        worst.states += m.states;
        worst.drops += m.drops;
        worst.copies += m.copies;
    }
    worst.check("seeded-150", 6.5, 28.0, 5, 12);
}

#[test]
fn edge_chaos() {
    let mut client = EdgePartyClient::new("p0");
    let hash = media_id_hash("one");
    let mut actual = 0.0;
    let mut drift = Vec::new();
    let mut seeks = 0;
    let mut seek: Option<(usize, f64)> = None;
    let mut rate = 1.0;
    let mut rng = Rng(8751);
    let mut flips = 0;
    for k in 0..600 {
        let server = WALL + k as f64 * 250.0;
        let wall = server
            + if k < 223 {
                -9000.0
            } else if k < 455 {
                51_000.0
            } else {
                -9000.0
            };
        if k % 16 == 0 {
            let up = 570.0 + rng.draw(60) as f64;
            let response = encode_ntp_packet(wall - 1200.0, server - 1200.0 + up, server - 1200.0 + up);
            assert!(client.on_binary_frame(&response, wall).is_some());
        }
        if k == 0 {
            assert!(client.clock().is_synced());
            let wire = client.encode_anchor_update(true, false, 1.0, 33.0, wall, hash, true);
            client.on_binary_frame(&wire, wall).unwrap();
        }
        if seek.is_some_and(|(at, _)| at == k) {
            actual = seek.take().unwrap().1;
        }
        client.set_player_state(hash, 500.0, seek.is_some());
        let next = match client.step_player(actual, wall, 0.25) {
            Some(EdgePlayerDirective::Play(PllAction::Seek { target_pos_s, .. })) => {
                assert!(seek.is_none());
                seek = Some((k + 8, target_pos_s));
                seeks += 1;
                1.0
            }
            Some(EdgePlayerDirective::Play(PllAction::Hold(r) | PllAction::SetRate(r))) => r,
            None if seek.is_some() => 1.0,
            other => panic!("unexpected directive {other:?}"),
        };
        assert!((0.97..=1.03).contains(&next));
        flips += usize::from((next - 1.0) * (rate - 1.0) < 0.0);
        rate = next;
        drift.push((actual - (33.0 + k as f64 * 0.25)).abs());
        if seek.is_none() {
            actual += rate * 0.25;
        }
    }
    drift.sort_by(f64::total_cmp);
    let p95 = drift[drift.len() * 95 / 100];
    println!("edge-1200ms     p95={p95:.3}s seeks={seeks} flips={flips}");
    assert!(p95 < 0.15 && seeks <= 3 && flips <= 10);
}

// Faithful simulation of `edge/party-worker/src/room.ts` (anchor rate-limit coalescing,
// `lastInput` replay check, `stampAnchor`, 60s idle probe + 15s grace, 45s empty-room wipe).
struct SimEdgePeer {
    client: EdgePartyClient,
    connected: bool,
    last_seen_ms: f64,
    probe_sent_ms: Option<f64>,
    tokens: f64,
    last_token_ms: f64,
    pending: Option<(TimelineAnchor, f64)>,
    last_input: Option<(u64, u64)>,
    clock_offset_ms: f64,
}

struct SimEdgeWorker {
    anchor: Option<TimelineAnchor>,
    empty_until: Option<f64>,
    peers: Vec<SimEdgePeer>,
}

impl SimEdgeWorker {
    fn new(ids: &[&str], offsets: &[f64], now: f64) -> Self {
        let peers = ids
            .iter()
            .zip(offsets)
            .map(|(id, &off)| SimEdgePeer {
                client: EdgePartyClient::new(*id),
                connected: true,
                last_seen_ms: now,
                probe_sent_ms: None,
                tokens: 6.0,
                last_token_ms: now,
                pending: None,
                last_input: None,
                clock_offset_ms: off,
            })
            .collect();
        Self { anchor: None, empty_until: None, peers }
    }

    fn next_rev(cur: Option<TimelineAnchor>, cand: TimelineAnchor) -> Option<(u64, u64)> {
        if let Some(c) = cur {
            if !c.is_superseded_by(&cand) {
                return None;
            }
            if cand.epoch > c.epoch {
                Some((c.epoch.checked_add(1)?, 0))
            } else if c.seq < u64::MAX {
                Some((c.epoch, c.seq + 1))
            } else {
                Some((c.epoch.checked_add(1)?, 0))
            }
        } else {
            Some((1, 1))
        }
    }

    fn stamp(cur: Option<TimelineAnchor>, cand: TimelineAnchor, rev: (u64, u64), now: f64) -> TimelineAnchor {
        let wall = cur.map_or(now, |c| now.max(c.anchor_wall_ms));
        let elapsed = wall - cand.anchor_wall_ms;
        let advance = if cand.playing && !cand.buffering_hold && cand.anchor_wall_ms > 0.0 && elapsed.abs() <= 5000.0 {
            elapsed.clamp(0.0, 2500.0) * f64::from(cand.rate) / 1000.0
        } else {
            0.0
        };
        TimelineAnchor {
            anchor_wall_ms: wall,
            anchor_pos_s: (cand.anchor_pos_s + advance).max(0.0),
            epoch: rev.0,
            seq: rev.1,
            ..cand
        }
    }

    fn throttle(&mut self, i: usize, now: f64) -> f64 {
        let p = &mut self.peers[i];
        p.tokens = (p.tokens + (now - p.last_token_ms).max(0.0) * 8.0 / 1000.0).min(6.0);
        p.last_token_ms = now;
        if p.tokens < 1.0 {
            ((1.0 - p.tokens) * 1000.0 / 8.0).ceil()
        } else {
            p.tokens -= 1.0;
            0.0
        }
    }

    fn commit(&mut self, publisher: usize, cand: TimelineAnchor, rev: (u64, u64), now: f64) {
        let stamped = Self::stamp(self.anchor, cand, rev, now);
        self.anchor = Some(stamped);
        let wire = stamped.encode();
        for (j, p) in self.peers.iter_mut().enumerate() {
            let skipped = j == publisher && cand.epoch == rev.0 && cand.seq > rev.1 && cand.seq - rev.1 <= 1024;
            p.pending = None;
            p.last_input = skipped.then_some((cand.epoch, cand.seq));
            if p.connected {
                let peer_wall = now + p.clock_offset_ms + 25.0;
                p.client.on_binary_frame(&wire, peer_wall);
            }
        }
    }

    fn recv_binary(&mut self, i: usize, bytes: &[u8], now: f64) {
        if !self.peers[i].connected {
            return;
        }
        self.peers[i].last_seen_ms = now;
        self.peers[i].probe_sent_ms = None;
        if bytes.len() == NTP_WIRE_LEN {
            if let Some(req) = decode_ntp_packet(bytes) {
                let reply = encode_ntp_packet(req.t1, now, now + 1.0);
                let peer_wall = now + self.peers[i].clock_offset_ms + 30.0;
                self.peers[i].client.on_binary_frame(&reply, peer_wall);
            }
            return;
        }
        if let Some(cand) = TimelineAnchor::decode(bytes) {
            self.publish(i, cand, now, false);
        }
    }

    fn recv_text(&mut self, i: usize, _raw: &str, now: f64) {
        if !self.peers[i].connected {
            return;
        }
        self.peers[i].last_seen_ms = now;
        self.peers[i].probe_sent_ms = None;
    }

    fn publish(&mut self, i: usize, cand: TimelineAnchor, now: f64, flushing: bool) {
        let rev = Self::next_rev(self.anchor, cand);
        let replay = self.peers[i].last_input.is_some_and(|(e, s)| e == cand.epoch && cand.seq <= s)
            && rev.is_none_or(|(_, rs)| cand.seq != rs);
        let superseded_pending = !flushing && self.peers[i].pending.is_some_and(|(p, _)| !p.is_superseded_by(&cand));
        let Some(rev) = rev else {
            if flushing {
                self.peers[i].pending = None;
            }
            return;
        };
        if replay || superseded_pending {
            if flushing {
                self.peers[i].pending = None;
            }
            return;
        }
        let wait = self.throttle(i, now);
        if wait > 0.0 {
            if (cand.epoch, cand.seq) == rev {
                self.peers[i].last_input = None;
            }
            self.peers[i].pending = Some((cand, now + wait));
            return;
        }
        self.commit(i, cand, rev, now);
    }

    fn alarm(&mut self, now: f64) {
        if self.peers.iter().all(|p| !p.connected) {
            if let Some(until) = self.empty_until {
                if now >= until {
                    self.anchor = None;
                    self.empty_until = None;
                }
            }
            return;
        }
        for i in 0..self.peers.len() {
            if !self.peers[i].connected {
                continue;
            }
            if let Some(sent) = self.peers[i].probe_sent_ms {
                if now - sent >= 15_000.0 {
                    self.peers[i].connected = false;
                    continue;
                }
            } else if now - self.peers[i].last_seen_ms >= 60_000.0 {
                self.peers[i].probe_sent_ms = Some(now);
                let ev = self.peers[i].client.on_text_frame(r#"{"type":"ping"}"#);
                assert_eq!(ev, Some(EdgeInboundEvent::Ping));
                let pong = self.peers[i].client.encode_pong();
                assert_eq!(pong, r#"{"type":"pong"}"#);
                self.recv_text(i, &pong, now + 40.0);
            }
        }
        for i in 0..self.peers.len() {
            if let Some((cand, due)) = self.peers[i].pending {
                if now >= due && self.peers[i].connected {
                    self.publish(i, cand, now, true);
                }
            }
        }
    }
}

#[test]
fn edge_multi_peer_worker_coalescing_idle_probe_and_3s_ntp_step() {
    let mut now = WALL;
    let mut w = SimEdgeWorker::new(&["host", "p1", "p2"], &[-400.0, 250.0, 1200.0], now);
    let hash = media_id_hash("ep1");

    // 1. Initial NTP calibration across all 3 peers.
    for _ in 0..4 {
        for i in 0..3 {
            let wall = now + w.peers[i].clock_offset_ms;
            let ping = w.peers[i].client.encode_ntp_ping(wall);
            w.recv_binary(i, &ping, now + 30.0);
        }
        now += 500.0;
    }
    for peer in &w.peers {
        assert!(peer.client.clock().is_synced());
        assert!((peer.client.clock().offset_ms() + peer.clock_offset_ms).abs() < 5.0);
    }

    // 2. Advance room cleanly to authoritative (1, 6), exhausting host's 6-token anchor burst!
    for step in 1..=6u64 {
        let wall = now + w.peers[0].clock_offset_ms;
        let wire = w.peers[0].client.encode_anchor_update(true, false, 1.0, step as f64 * 10.0, wall, hash, false);
        w.recv_binary(0, &wire, now + 20.0);
        now += 10.0;
    }
    assert_eq!(w.anchor.map(|a| (a.epoch, a.seq)), Some((1, 6)));

    // 3. 25-step rapid scrub ((1, 7..=31)) while bucket is empty -> ALL 25 coalesce into ONE (1, 7)!
    for step in 1..=25u64 {
        let wall = now + w.peers[0].clock_offset_ms;
        let wire =
            w.peers[0].client.encode_anchor_update(true, false, 1.0, 100.0 + step as f64 * 5.0, wall, hash, false);
        w.recv_binary(0, &wire, now + 5.0);
        now += 2.0;
    }
    assert_eq!(w.anchor.map(|a| (a.epoch, a.seq)), Some((1, 6)));
    // Fire worker alarm when token refills -> commits coalesced (1, 7) with final position 225.0!
    now += 200.0;
    w.alarm(now);
    assert_eq!(w.anchor.map(|a| (a.epoch, a.seq)), Some((1, 7)));
    assert!((w.anchor.unwrap().anchor_pos_s - 225.0).abs() < 0.5);
    for (i, peer) in w.peers.iter().enumerate() {
        assert_eq!(
            peer.client.authoritative_anchor().map(|a| (a.epoch, a.seq)),
            Some((1, 7)),
            "peer {i} dropped coalesced (1, 7)"
        );
    }

    // 4. Subsequent edit from host mints anchor.seq + 1 = (1, 8) and MUST be accepted by worker!
    now += 300.0;
    let wall = now + w.peers[0].clock_offset_ms;
    let next_wire = w.peers[0].client.encode_anchor_update(true, false, 1.0, 300.0, wall, hash, false);
    let next_decoded = TimelineAnchor::decode(&next_wire).unwrap();
    assert_eq!((next_decoded.epoch, next_decoded.seq), (1, 8));
    w.recv_binary(0, &next_wire, now + 20.0);
    assert_eq!(w.anchor.map(|a| (a.epoch, a.seq)), Some((1, 8)));
    for peer in &w.peers {
        assert_eq!(peer.client.authoritative_anchor().map(|a| (a.epoch, a.seq)), Some((1, 8)));
    }

    // 5. 65s steady-state playback: keepalive_due + worker idle probe keep ALL peers alive!
    //    Halfway through, inject a 3s forward wall-clock step on peer 1 and verify immediate NTP reset.
    let mut p1_pos = w.anchor.unwrap().target_pos_at(now);
    w.peers[1].client.set_player_state(hash, 1000.0, false);
    for tick in 0..260u64 {
        now += 250.0;
        if tick == 100 {
            // 3s forward wall-clock step on p1!
            w.peers[1].clock_offset_ms += 3_000.0;
            // Send an NTP sample right after step to confirm immediate reset (not 30s linger).
            let wall1 = now + w.peers[1].clock_offset_ms;
            let ping = w.peers[1].client.encode_ntp_ping(wall1);
            w.recv_binary(1, &ping, now + 30.0);
            assert!(
                (w.peers[1].client.clock().offset_ms() + w.peers[1].clock_offset_ms).abs() < 10.0,
                "3s NTP clock step lingered instead of resetting immediately"
            );
        }
        // Peer 0 uses proactive keepalive_due; peer 2 relies on worker 60s {"type":"ping"} -> {"type":"pong"} probe!
        let wall0 = now + w.peers[0].clock_offset_ms;
        if w.peers[0].client.keepalive_due(wall0) {
            let ping = w.peers[0].client.encode_ntp_ping(wall0);
            w.recv_binary(0, &ping, now + 20.0);
        }
        w.alarm(now);
        let wall1 = now + w.peers[1].clock_offset_ms;
        match w.peers[1].client.step_player(p1_pos, wall1, 0.25) {
            Some(EdgePlayerDirective::Play(PllAction::Hold(r) | PllAction::SetRate(r))) => p1_pos += r * 0.25,
            Some(EdgePlayerDirective::Play(PllAction::Seek { target_pos_s, .. })) => p1_pos = target_pos_s,
            other => panic!("unexpected directive during 65s playback: {other:?}"),
        }
        let true_pos = w.anchor.unwrap().target_pos_at(now);
        assert!((p1_pos - true_pos).abs() < 0.25, "p1 drifted after 3s NTP step: p1={p1_pos:.3} true={true_pos:.3}");
    }
    for (i, peer) in w.peers.iter().enumerate() {
        assert!(peer.connected, "peer {i} timed out during 65s steady playback");
    }

    // 6. Post-empty-wipe reconnect: all disconnect for 46s -> worker wipes -> reset_session accepts (1, 1).
    for p in &mut w.peers {
        p.connected = false;
    }
    w.empty_until = Some(now + 45_000.0);
    now += 46_000.0;
    w.alarm(now);
    assert!(w.anchor.is_none());
    w.peers[0].connected = true;
    w.peers[0].client.reset_session();
    let fresh = w.peers[0].client.encode_anchor_update(true, false, 1.0, 5.0, now, hash, false);
    w.recv_binary(0, &fresh, now + 10.0);
    assert_eq!(w.peers[0].client.authoritative_anchor().map(|a| (a.epoch, a.seq)), Some((1, 1)));
}

#[test]
fn sleeping_host_accepts_one_stable_successor() {
    let mut s = Sim::new(6, 0, 55, NORMAL);
    s.start();
    s.run(7000);
    let next = s.peers[0].room.state().unwrap().members[1].id().to_owned();
    s.peers[0].wake = s.now + 60_000;
    s.run(18_000);
    assert!(s.peers.iter().all(|p| p.room.state().unwrap().host_id.as_deref() == Some("p0")));
    s.run(20_000);
    for peer in &s.peers[1..] {
        assert_eq!(peer.room.state().unwrap().host_id.as_ref(), Some(&next));
    }
    // Mutate rules while host is still asleep to confirm wake recovery accepts changed rules.
    let next_idx = s.peers.iter().position(|p| p.room.state().unwrap().me == next).unwrap();
    let (n_now, n_wall) = (s.peer_now(next_idx) as f64, s.wall(next_idx));
    let fx = s.peers[next_idx].room.set_rules(
        RulesPatch { control: Some(RoomControl::Host), locked: Some(true), ..Default::default() },
        n_now,
        n_wall,
    );
    s.dispatch(next_idx, fx);
    s.run(35_000);
    for peer in &s.peers {
        let st = peer.room.state().unwrap();
        assert_eq!(st.host_id.as_ref(), Some(&next));
        assert_eq!(st.rules.host.as_ref(), Some(&next));
        assert_eq!(st.rules.control, RoomControl::Host);
        assert!(st.rules.locked);
        assert!(st.members.iter().all(|m| !m.lost));
    }
}

#[test]
fn dead_host_mid_hold_local_lease_convergence_and_budget_carryover() {
    let mut s = Sim::new(4, 0, 303, NORMAL);
    for p in &mut s.peers {
        p.player.exact_seek = true;
    }
    s.start();
    // Run past startup loading grace (HOLD_MAX_MS) so any subsequent hold is a stall hold.
    s.run(16_000);
    assert!(s.peers.iter().all(|p| !p.room.state().unwrap().playback.as_ref().unwrap().timeline.held));

    // Determine deterministic successor (`members[1]`) and two other guests (staller & staggered peer).
    let succ_id = s.peers[0].room.state().unwrap().members[1].id().to_owned();
    let succ_idx = s.peers.iter().position(|p| p.room.state().unwrap().me == succ_id).unwrap();
    let others: Vec<usize> = (1..4).filter(|&i| i != succ_idx).collect();
    let (staller_idx, staggered_idx) = (others[0], others[1]);

    // Trigger a stall hold via staller_idx buffering.
    s.peers[staller_idx].player.engine.buffering = true;
    s.peers[staller_idx].player.exhausted = true;
    s.peers[staller_idx].player.reserve = 0.0;
    s.peers[staller_idx].player.throughput = 0.0;

    let mut hold_started_at = None;
    for _ in 0..80 {
        s.run(100);
        if s.playback(0).timeline.held && s.playback(succ_idx).timeline.held && s.playback(staller_idx).timeline.held {
            hold_started_at = Some(s.now);
            break;
        }
    }
    let hold_start = hold_started_at.expect("host must activate stall hold for buffering peer");
    let hold_v = s.playback(0).timeline.v;
    for _ in 0..50 {
        s.run(100);
        if s.playback(staggered_idx).timeline.held {
            break;
        }
    }
    assert!(s.playback(staggered_idx).timeline.held, "staggered peer must receive held=true before host drops");

    // The others miss what p0 says at last, so that their leases end before that of the staggered peer.
    let deaf_from = s.now;
    s.peers[succ_idx].blackout = s.now + 3_600;
    s.peers[staller_idx].blackout = s.now + 3_600;
    s.run(3_600);
    assert!(s.playback(0).timeline.held, "host must still be mid-hold when it silently drops");

    // Host p0 silently drops mid-hold (NO Bye! Removed from presence so it enters missing).
    s.peers[0].active = false;
    s.tracks.remove("p0");
    s.presence();

    // Advance until succ_idx locally releases, one lease after it last heard of the hold.
    let mut local_release_at = None;
    let deadline_local = deaf_from + (room::HOLD_LEASE_MS as u64) + 1_000;
    while s.now < deadline_local {
        s.run(100);
        if !s.playback(succ_idx).timeline.held {
            local_release_at = Some(s.now);
            break;
        }
    }
    let local_release_at = local_release_at.expect("successor must locally release within ~12-13s, not 26-30s");
    assert!(
        local_release_at - deaf_from <= (room::HOLD_LEASE_MS as u64) + 1_000,
        "local release took {}ms",
        local_release_at - deaf_from
    );
    assert!(local_release_at > hold_start + (room::HOLD_LEASE_MS as u64), "what the host says must renew the lease");
    s.run(300);
    assert!(!s.playback(staller_idx).timeline.held, "staller must locally release within ~12-13s, not 26-30s");
    assert_eq!(
        s.peers[succ_idx].room.state().unwrap().host_id.as_deref(),
        Some("p0"),
        "local lease must release BEFORE host failover"
    );
    assert!(s.playback(staggered_idx).timeline.held, "staggered peer should still be on its later lease");

    // Let staggered peer also locally release ~4s later, creating a ~4s position split before failover.
    s.run(5_000);
    assert!(!s.playback(staggered_idx).timeline.held, "staggered peer must also release on its own 12s local lease");
    let pre_failover_gap = (s.playback(succ_idx).expected_position(s.peer_now(succ_idx) as f64)
        - s.playback(staggered_idx).expected_position(s.peer_now(staggered_idx) as f64))
    .abs();
    assert!(
        pre_failover_gap > 2.5,
        "expected staggered peers to be ~4s apart before failover, got {pre_failover_gap:.2}s"
    );

    // Keep staller_idx buffering across host failover! Verify promoted host publishes { held: false }
    // and respects the carried-over cooldown (20s from local_release_at) without chaining a hold.
    let mut failover_at = None;
    let cooldown_end = local_release_at + 19_500;
    while s.now < cooldown_end {
        s.run(250);
        if s.peers[succ_idx].room.state().unwrap().host_id.as_deref() == Some(succ_id.as_str()) {
            failover_at.get_or_insert(s.now);
            assert!(
                !s.playback(succ_idx).timeline.held,
                "promoted host chained a hold at {}ms during carried-over cooldown (local_release={local_release_at})",
                s.now
            );
        }
    }
    let failover_at = failover_at.expect("successor must be promoted to host once dead host crosses LIVE_MS");
    assert!(failover_at < cooldown_end - 2_000, "failover should happen well inside cooldown window");

    // Right after failover (still inside cooldown), promoted host MUST have published a fresh
    // authoritative { held: false } revision so staggered peers already converged tightly!
    let succ_tl = s.playback(succ_idx).timeline.clone();
    assert_eq!(succ_tl.by, succ_id, "promoted host must publish a fresh authoritative revision");
    assert!(succ_tl.v > hold_v, "promoted host must advance timeline version past dead host's hold");
    assert!(!succ_tl.held);

    let succ_pos = s.playback(succ_idx).expected_position(s.peer_now(succ_idx) as f64);
    for i in [succ_idx, staller_idx, staggered_idx] {
        let st = s.peers[i].room.state().unwrap();
        assert_eq!(st.host_id.as_deref(), Some(succ_id.as_str()), "peer {i} must recognize promoted host");
        let tl = &st.playback.as_ref().unwrap().timeline;
        assert_eq!(
            (tl.v, &tl.by, tl.paused, tl.held),
            (succ_tl.v, &succ_tl.by, false, false),
            "peer {i} timeline mismatch"
        );
        let pos = s.playback(i).expected_position(s.peer_now(i) as f64);
        assert!(
            (pos - succ_pos).abs() < 0.35,
            "staggered peer {i} did not converge after promoted host published held=false: succ={succ_pos:.2} p{i}={pos:.2}"
        );
    }
    assert!(
        (s.peers[succ_idx].player.engine.current_time - s.peers[staggered_idx].player.engine.current_time).abs() < 0.5,
        "staggered player did not converge to promoted host: succ={:.2} staggered={:.2}",
        s.peers[succ_idx].player.engine.current_time,
        s.peers[staggered_idx].player.engine.current_time
    );

    // Even after the cooldown, the room does not wait for the same one over and over.
    let mut post_cooldown_held_ms = 0u64;
    let budget_check_end = local_release_at + 36_000;
    while s.now < budget_check_end {
        s.run(250);
        if s.playback(succ_idx).timeline.held {
            post_cooldown_held_ms += 250;
        }
    }
    assert!(
        post_cooldown_held_ms <= 10_500,
        "the carried-over budget should allow one more hold at most, got {post_cooldown_held_ms}ms"
    );
}

#[test]
fn missing_author_relay_recovers_promptly_without_32s_split() {
    let mut s = Sim::new(4, 0, 304, NORMAL);
    // Connect sequentially with zero skew so member join order is strictly p0 < p1 < p2 < p3.
    for p in &mut s.peers {
        p.skew = 0.0;
    }
    for i in 0..4 {
        s.connect(i);
        s.run(200);
    }
    s.run(8_000);

    let base_v = s.playback(0).timeline.v;
    assert_eq!(s.peers[0].room.state().unwrap().rules.control, RoomControl::Everyone);
    assert!(!s.playback(0).timeline.paused);
    let member_ids: Vec<&str> = s.peers[0].room.state().unwrap().members.iter().map(Member::id).collect();
    assert_eq!(member_ids, vec!["p0", "p1", "p2", "p3"]);

    // Guest B (p1) pauses & seeks to 222.0s. Deliver ONLY to Peer C (p2), dropping to Host (p0) and Peer D (p3).
    let (p1_now, p1_wall) = (s.peer_now(1) as f64, s.wall(1));
    let (ok, p1_fx) = s.peers[1].room.party_act(
        ActPatch { paused: Some(true), position: Some(222.0), ..Default::default() },
        p1_now,
        p1_wall,
    );
    assert!(ok);
    let edit_msg = p1_fx
        .into_iter()
        .find_map(|fx| match fx {
            RoomEffect::Send(v) if v["t"] == "state" => Some(v),
            _ => None,
        })
        .expect("p1 edit must emit state message");
    s.deliver(2, Packet::Broadcast(edit_msg));

    let edit_v = base_v + 1;
    assert_eq!(s.playback(2).timeline.v, edit_v);
    assert_eq!(s.playback(2).timeline.by, "p1");
    assert!(s.playback(2).timeline.paused);
    assert_eq!(s.playback(0).timeline.v, base_v);
    assert!(!s.playback(0).timeline.paused);

    // Guest B (p1) silently drops immediately (no Bye!) -> enters `missing` on p0, p2, p3.
    s.peers[1].active = false;
    s.tracks.remove("p1");
    s.presence();
    s.run(500);

    // Confirm p1 is in Host's members as reconnecting (i.e. inside `missing`, NOT yet expired).
    let p1_on_host = s.peers[0]
        .room
        .state()
        .unwrap()
        .members
        .iter()
        .find(|m| m.id() == "p1")
        .expect("p1 must remain in members while in missing");
    assert!(p1_on_host.reconnecting && !p1_on_host.lost);

    // Security check: younger Peer D (p3) is NOT the oldest live other peer on Host (p2 is), so
    // its forged relay for missing author p1 must be REJECTED by Host!
    let forged_tl = Timeline { v: edit_v + 5, by: "p1".into(), position: 999.0, ..s.playback(0).timeline.clone() };
    s.deliver(0, Packet::Broadcast(json!({"t": "state", "from": "p3", "tl": forged_tl})));
    assert_eq!(s.playback(0).timeline.v, base_v, "Host must reject missing-author relay from non-oldest peer p3");

    // Advance 12s (well under LIVE_MS + GONE_MS = 32s!). Host's heartbeat triggers Peer C (p2)
    // to relay p1's edit, and Host MUST accept it promptly while p1 is still in `missing`.
    s.run(12_000);
    assert!(
        s.peers[0].room.state().unwrap().members.iter().any(|m| m.id() == "p1"),
        "p1 should still be in missing (< 32s), proving recovery did not wait for 32s expiry"
    );
    for i in [0usize, 2, 3] {
        let tl = &s.playback(i).timeline;
        assert_eq!(
            (tl.v, tl.by.as_str(), tl.paused),
            (edit_v, "p1", true),
            "peer {i} must converge promptly to missing author p1's edit via oldest live peer p2"
        );
        assert!((tl.position - 222.0).abs() < 0.5, "peer {i} position mismatch: {}", tl.position);
    }
}
