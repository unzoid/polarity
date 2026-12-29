//! What people meet in a watch party: rooms that hear each other at once, over a simulated clock.

use std::collections::{BTreeMap, BTreeSet};

use polar_party::*;

const WALL: f64 = 1_000_000.0;

fn media(video: &str) -> PartyMedia {
    PartyMedia {
        kind: "series".into(),
        meta_id: "show".into(),
        video_id: video.into(),
        label: None,
        hint: None,
        url: None,
    }
}

#[derive(Default)]
struct Hall {
    rooms: BTreeMap<String, PartyRoom>,
    entries: BTreeMap<String, PartyPresence>,
    offline: BTreeSet<String>,
    now: f64,
    said: usize,
}

impl Hall {
    fn with_host(video: &str) -> Self {
        let mut hall = Self::default();
        let mut room = PartyRoom::new();
        let name = String::from("host");
        room.start_party(Some("TEST42".into()), name.clone(), name, String::new(), media(video), 0.0, false, 0.0);
        room.identify(Some("k_host".into()));
        hall.rooms.insert("host".into(), room);
        hall.connect("host");
        hall
    }

    /// `account` comes in as `id`, which is another one each time.
    fn join(&mut self, id: &str, account: &str) {
        let mut room = PartyRoom::new();
        room.join_party("TEST42", id.into(), id.into(), String::new(), self.now, self.now + WALL).unwrap();
        room.identify(Some(account.into()));
        self.rooms.insert(id.into(), room);
        self.connect(id);
    }

    fn connect(&mut self, id: &str) {
        self.with(id, |room, now| room.handle_connection(ConnectionEvent::Joined, None, now));
        self.tell_entries();
    }

    fn drop_out(&mut self, id: &str) {
        self.offline.insert(id.into());
        self.entries.remove(id);
        self.tell_entries();
    }

    fn come_back(&mut self, id: &str) {
        self.offline.remove(id);
        self.connect(id);
    }

    fn online(&self) -> Vec<String> {
        self.rooms.keys().filter(|id| !self.offline.contains(*id)).cloned().collect()
    }

    fn tell_entries(&mut self) {
        let list: Vec<_> = self.entries.values().cloned().collect();
        for id in self.online() {
            self.with(&id, |room, now| room.handle_presence(list.clone(), now, now + WALL));
        }
    }

    fn with(&mut self, id: &str, does: impl FnOnce(&mut PartyRoom, f64) -> Vec<RoomEffect>) {
        let effects = does(self.rooms.get_mut(id).unwrap(), self.now);
        self.settle(id, effects);
    }

    fn settle(&mut self, id: &str, effects: Vec<RoomEffect>) {
        for effect in effects {
            let is_offline = self.offline.contains(id);
            match effect {
                RoomEffect::Send(message) if !is_offline => {
                    self.said += 1;
                    for other in self.online() {
                        self.with(&other, |room, now| room.handle_message(&message, now, now + WALL));
                    }
                }
                RoomEffect::Track(entry) if !is_offline => {
                    self.entries.insert(id.into(), entry);
                    self.tell_entries();
                }
                RoomEffect::Close => {
                    if self.entries.remove(id).is_some() {
                        self.tell_entries();
                    }
                }
                RoomEffect::Reconnect if !is_offline => self.connect(id),
                _ => {}
            }
        }
    }

    fn pass(&mut self, seconds: f64) {
        let end = self.now + seconds * 1000.0;
        while self.now < end {
            self.now += 250.0;
            for id in self.rooms.keys().cloned().collect::<Vec<_>>() {
                self.with(&id, |room, now| room.tick(now, now + WALL));
            }
        }
    }

    fn rule(&mut self, patch: RulesPatch) {
        self.with("host", |room, now| room.set_rules(patch, now, now + WALL));
    }

    fn act(&mut self, id: &str, patch: ActPatch) {
        self.with(id, |room, now| room.party_act(patch, now, now + WALL).1);
    }

    fn put_on(&mut self, video: &str) {
        let patch =
            ActPatch { media: Some(media(video)), position: Some(0.0), paused: Some(false), ..Default::default() };
        self.act("host", patch);
    }

    fn state(&self, id: &str) -> &PartyState {
        self.rooms[id].state().unwrap()
    }

    fn at(&self, id: &str) -> f64 {
        self.rooms[id].expected_position(self.now).unwrap()
    }

    fn is_held(&self, id: &str) -> bool {
        self.state(id).playback.as_ref().unwrap().timeline.held
    }

    fn waiting(&mut self, id: &str, is_waiting: bool) {
        self.with(id, |room, now| room.set_waiting(is_waiting, now));
    }
}

fn hall_of_two() -> Hall {
    let mut hall = Hall::with_host("e1");
    hall.join("guest", "k_guest");
    hall.waiting("guest", false);
    hall.pass(20.0);
    hall
}

#[test]
fn whoever_asks_to_come_in_waits_for_the_host() {
    let mut hall = Hall::with_host("e1");
    hall.rule(RulesPatch { approve: Some(true), ..Default::default() });
    hall.join("guest", "k_guest");
    hall.pass(300.0);
    assert!(hall.state("guest").knocking);
    assert_eq!(hall.state("host").knockers.len(), 1);
    hall.with("host", |room, now| room.welcome("guest", now, now + WALL));
    hall.pass(1.0);
    assert!(!hall.state("guest").knocking);
}

#[test]
fn nobody_waits_at_the_door_of_an_empty_room() {
    let mut hall = Hall::with_host("e1");
    hall.rule(RulesPatch { approve: Some(true), ..Default::default() });
    hall.join("guest", "k_guest");
    hall.pass(40.0);
    hall.drop_out("host");
    hall.pass(75.0);
    assert!(hall.rooms["guest"].state().is_none());
    assert!(hall.rooms["guest"].exit().is_some());
}

#[test]
fn whoever_was_removed_has_to_ask() {
    let mut hall = hall_of_two();
    hall.with("host", |room, now| room.kick("guest", now, now + WALL));
    assert!(hall.rooms["guest"].state().is_none());
    hall.join("again", "k_guest");
    hall.pass(60.0);
    assert!(hall.state("again").knocking);
    assert_eq!(hall.state("host").members.len(), 1);
    assert_eq!(hall.state("host").knockers.len(), 1);

    hall.with("host", |room, now| room.deny("again", now));
    assert!(hall.rooms["again"].state().is_none());
    hall.join("pest", "k_guest");
    hall.pass(3.0);
    assert!(hall.rooms["pest"].state().is_none(), "whoever was turned away can't ask again at once");
    assert!(hall.state("host").knockers.is_empty());

    hall.pass(150.0);
    hall.join("sorry", "k_guest");
    hall.pass(3.0);
    hall.with("host", |room, now| room.welcome("sorry", now, now + WALL));
    hall.pass(3.0);
    assert!(!hall.state("sorry").knocking);
    assert!(hall.state("host").rules.out.iter().all(|out| out != "k_guest"));
}

#[test]
fn removing_one_leaves_others_of_the_same_account() {
    let mut hall = hall_of_two();
    hall.join("tablet", "k_guest");
    hall.join("friend", "k_friend");
    hall.pass(3.0);
    hall.with("host", |room, now| room.kick("guest", now, now + WALL));
    hall.pass(3.0);
    assert!(hall.rooms["guest"].state().is_none());
    assert!(hall.rooms["tablet"].state().is_some_and(|state| !state.knocking));
    assert!(hall.rooms["friend"].state().is_some_and(|state| !state.knocking));
}

#[test]
fn an_episode_waits_at_its_beginning_for_who_loads_it() {
    let mut hall = hall_of_two();
    hall.put_on("e2");
    hall.waiting("host", true);
    hall.pass(3.0);
    hall.waiting("host", false);
    hall.waiting("guest", true);
    for _ in 0..25 {
        hall.pass(1.0);
        assert!(hall.is_held("guest") && hall.is_held("host"), "released at {}", hall.now);
        assert_eq!(hall.at("guest"), 0.0);
    }
    hall.waiting("guest", false);
    hall.pass(5.0);
    assert!(!hall.is_held("host") && !hall.is_held("guest"));
    assert!(hall.at("guest") > 3.0);
}

#[test]
fn who_never_loads_it_does_not_stop_the_room_for_good() {
    let mut hall = hall_of_two();
    hall.put_on("e2");
    hall.waiting("guest", true);
    hall.pass(62.0);
    assert!(!hall.is_held("host"));
}

#[test]
fn the_host_can_start_anyway() {
    let mut hall = hall_of_two();
    hall.put_on("e2");
    hall.waiting("guest", true);
    hall.pass(5.0);
    assert!(hall.is_held("host"));
    assert_eq!(hall.rooms["host"].waits_for(hall.now).len(), 1);
    hall.with("host", |room, now| room.start_now(now, now + WALL));
    assert!(!hall.is_held("host") && !hall.is_held("guest"));
    hall.pass(20.0);
    assert!(hall.at("host") > 19.0);
}

#[test]
fn a_position_says_that_somebody_is_ready() {
    let mut hall = hall_of_two();
    hall.put_on("e2");
    hall.waiting("guest", true);
    hall.pass(5.0);
    hall.with("guest", |room, _| room.report_position("e2", 0.0, true, false, None));
    hall.pass(0.5);
    assert!(!hall.is_held("host"));
}

#[test]
fn a_late_guest_does_not_stop_a_running_film() {
    let mut hall = hall_of_two();
    hall.join("late", "k_late");
    for _ in 0..20 {
        hall.pass(1.0);
        assert!(!hall.is_held("host"));
    }
}

#[test]
fn a_room_waits_for_who_buffers_from_the_start() {
    let mut hall = hall_of_two();
    assert!(hall.state("guest").rules.stall);
    let before = hall.at("host");
    hall.with("guest", |room, now| room.set_buffering(true, now));
    hall.pass(8.0);
    hall.with("guest", |room, now| room.set_buffering(false, now));
    hall.pass(1.0);
    assert!(hall.at("host") - before < 4.0, "the room went on for {}", hall.at("host") - before);
    assert!(!hall.is_held("host"));
}

#[test]
fn a_host_gets_the_room_back() {
    for seconds in [15.0, 40.0, 90.0] {
        let mut hall = hall_of_two();
        hall.drop_out("host");
        hall.pass(seconds);
        let said = hall.said;
        hall.come_back("host");
        hall.pass(20.0);
        for id in ["host", "guest"] {
            assert_eq!(hall.state(id).host_id.as_deref(), Some("host"), "after {seconds} s, as {id} sees it");
        }
        assert!(hall.said - said < 200, "{} messages to settle who is the host", hall.said - said);
    }
}

#[test]
fn a_host_who_gave_the_room_away_does_not_get_it_back() {
    let mut hall = hall_of_two();
    hall.with("host", |room, now| room.make_host("guest", now, now + WALL));
    hall.pass(30.0);
    assert_eq!(hall.state("host").host_id.as_deref(), Some("guest"));
}

#[test]
fn another_version_shows() {
    let mut hall = hall_of_two();
    hall.with("host", |room, _| room.report_position("e1", 1.0, false, false, Some(3000.0)));
    hall.with("guest", |room, _| room.report_position("e1", 1.0, false, false, Some(3002.0)));
    assert_eq!(hall.rooms["host"].length_gap("guest"), None);
    hall.with("guest", |room, _| room.report_position("e1", 1.0, false, false, Some(3060.0)));
    assert_eq!(hall.rooms["host"].length_gap("guest"), Some(60.0));
    assert_eq!(hall.rooms["guest"].length_gap("guest"), Some(60.0));
}

#[test]
fn a_held_room_can_be_paused() {
    let mut hall = hall_of_two();
    hall.put_on("e2");
    hall.waiting("guest", true);
    hall.pass(3.0);
    hall.act("guest", ActPatch { paused: Some(true), ..Default::default() });
    hall.waiting("guest", false);
    hall.pass(10.0);
    assert!(hall.state("host").playback.as_ref().unwrap().timeline.paused);
    assert_eq!(hall.at("host"), 0.0);
}

fn engine(at: f64, is_buffering: bool) -> EngineSnapshot {
    EngineSnapshot {
        current_time: at,
        duration: 3000.0,
        paused: false,
        ended: false,
        playback_rate: 1.0,
        started: true,
        buffering: is_buffering,
    }
}

#[test]
fn the_room_hears_of_a_seek_before_it_has_loaded() {
    let mut hall = hall_of_two();
    let room = hall.state("host").playback.clone().unwrap();
    let now = hall.now;
    let at = room.expected_position(now);
    let mut follower = PartyFollower::new("e1");
    follower.set_eager(true);
    follower.tick(Some(&room), &engine(at, false), now);
    follower.on_seeking(Some(&room), &engine(600.0, true), now + 250.0);
    let told = (1..8).find(|&k| {
        let at = now + 250.0 + 250.0 * f64::from(k);
        let does = follower.tick(Some(&room), &engine(600.0, true), at);
        does.iter().any(|c| matches!(c, FollowerCommand::Act { position: Some(p), .. } if *p == 600.0))
    });
    assert!(told.is_some_and(|k| k <= 2), "told after {told:?} steps");
    // The room comes along, and what still loads there must not start over.
    hall.pass(1.0);
    let now = hall.now;
    hall.act("host", ActPatch { position: Some(600.0), ..Default::default() });
    let room = hall.state("host").playback.clone().unwrap();
    for k in 0..12 {
        let does = follower.tick(Some(&room), &engine(600.0, true), now + 250.0 * f64::from(k));
        assert!(!does.iter().any(|c| matches!(c, FollowerCommand::Seek(_))), "{does:?}");
    }
}
