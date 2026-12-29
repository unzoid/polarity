//! Player follower sync engine (`src/components/player/partyFollower.ts`).
//! Keeps a player engine aligned with the watch party timeline via pause/play, two speeds of drift
//! correction and seek-lag-compensated jumps, while recognizing local viewer actions.

use crate::room::Playback;

/// Within this drift (s), leave playback rate at 1.0.
pub const IN_SYNC: f64 = 0.12;
/// Beyond this drift (s), nudge playback rate by 3% or 8%.
pub const NUDGE: f64 = 0.35;
const RATE_DWELL_MS: f64 = 2_000.0;
/// Beyond this drift (s), issue a catch-up seek.
pub const JUMP: f64 = 2.0;
/// Window (ms) in which our own play/pause/seek echoes back from the player engine.
pub const ECHO_MS: f64 = 1500.0;
/// When paused, a local seek larger than this counts as a viewer action.
pub const PAUSED_MOVE: f64 = 0.25;
/// When paused and the room moves (frame step or paused seek), follow to within this.
pub const EXACT: f64 = 0.005;
/// Local seek debounce (ms) before broadcasting to the room.
pub const SEEK_SETTLE_MS: f64 = 300.0;
pub const FOLLOW_MS: u64 = 250;

pub const BUFFERING_SHOWN_MS: f64 = 1000.0;
pub const START_GRACE_MS: f64 = 2000.0;
pub const START_BUFFER_MS: f64 = 3000.0;

pub fn stall_shown_after(since_start_ms: f64) -> f64 {
    if since_start_ms < START_GRACE_MS {
        START_BUFFER_MS
    } else {
        BUFFERING_SHOWN_MS
    }
}

/// Snapshot of the local player engine passed into `PartyFollower`.
#[derive(Debug, Clone, Copy)]
pub struct EngineSnapshot {
    pub current_time: f64,
    pub duration: f64,
    pub paused: bool,
    pub ended: bool,
    pub playback_rate: f64,
    pub started: bool,
    pub buffering: bool,
}

/// Commands the follower wants executed on the local player or broadcast to the room.
#[derive(Debug, Clone, PartialEq)]
pub enum FollowerCommand {
    Play,
    Pause,
    Seek(f64),
    SetRate(f64),
    Act { paused: Option<bool>, position: Option<f64> },
}

// A decoder may report both the old playhead and the preceding GOP, even after
// a newer seek has replaced this one in the player queue.
const SNAP_BEHIND_S: f64 = 12.0;
const SNAP_AHEAD_S: f64 = 1.5;
const SEEK_TIMEOUT_MS: f64 = 12_000.0;

#[derive(Debug, Clone, Copy)]
struct Seek {
    target: f64,
    origin: f64,
    sent: f64,
    playing: bool,
}

impl Seek {
    fn near_target(self, at: f64) -> bool {
        (self.target - SNAP_BEHIND_S..=self.target + SNAP_AHEAD_S).contains(&at)
    }

    fn matches(self, at: f64) -> bool {
        self.near_target(at) || (at - self.origin).abs() <= PAUSED_MOVE
    }
}

#[derive(Debug, Clone, Default)]
pub struct PartyFollower {
    video_id: String,
    synced: bool,
    cmd_paused: Option<(bool, f64)>,
    pending: Option<Seek>,
    echoes: std::collections::VecDeque<(Seek, f64)>,
    seek_lag: f64,
    measured_snap: f64,
    retry_at: f64,
    burst: u32,
    last_room: Option<Playback>,
    viewer_seek: Option<f64>,
    held_at: Option<f64>,
    nudge: i8,
    rate_changed_at: Option<f64>,
    last_stall: Option<f64>,
    stopped: bool,
    /// Tells the room of a seek before the stream is there, because the room waits for whoever loads.
    is_eager: bool,
}

fn is_held(p: &Playback) -> bool {
    p.timeline.paused || p.timeline.held
}

impl PartyFollower {
    fn push_rate(&mut self, engine: &EngineSnapshot, now_ms: f64, reset: bool, cmds: &mut Vec<FollowerCommand>) {
        if reset {
            self.nudge = 0;
        }
        let step = if self.nudge.abs() == 2 { 0.08 } else { 0.03 };
        let desired = 1.0 + step * f64::from(self.nudge.signum());
        if engine.playback_rate.is_finite()
            && ((engine.playback_rate - desired).abs() < 1e-6
                || (!reset && self.rate_changed_at.is_some_and(|at| now_ms - at < RATE_DWELL_MS)))
        {
            return;
        }
        self.rate_changed_at = Some(now_ms);
        cmds.push(FollowerCommand::SetRate(desired));
    }

    pub fn new(video_id: impl Into<String>) -> Self {
        Self { video_id: video_id.into(), seek_lag: 0.4, ..Default::default() }
    }

    pub fn video_id(&self) -> &str {
        &self.video_id
    }

    fn on_room<'a>(&self, room: Option<&'a Playback>) -> Option<&'a Playback> {
        room.filter(|p| p.timeline.media.video_id == self.video_id)
    }

    pub fn restart(&mut self) {
        *self = Self { is_eager: self.is_eager, ..Self::new(std::mem::take(&mut self.video_id)) };
    }

    pub fn set_eager(&mut self, on: bool) {
        self.is_eager = on;
    }

    pub fn stop(&mut self) -> Vec<FollowerCommand> {
        self.stopped = true;
        vec![FollowerCommand::SetRate(1.0)]
    }

    fn finish_seek(&mut self, now_ms: f64, superseded: bool) {
        if let Some(seek) = self.pending.take() {
            if self.echoes.len() >= 32 {
                self.echoes.pop_front();
            }
            let until = if superseded { seek.sent + SEEK_TIMEOUT_MS } else { now_ms };
            self.echoes.push_back((seek, until.max(now_ms) + ECHO_MS));
        }
    }

    // Only discontinuities bypass backoff. A temporary stall hold and its
    // release also increment v, but must not restart a slow seek loop.
    fn observe(&mut self, p: &Playback, now_ms: f64) -> bool {
        let changed = self
            .last_room
            .as_ref()
            .is_none_or(|old| old.timeline.v != p.timeline.v || old.timeline.by != p.timeline.by);
        if !changed {
            return false;
        }
        let moved = self.last_room.as_ref().is_some_and(|old| {
            let delta = (p.expected_position(now_ms) - old.expected_position(now_ms)).abs();
            let same_mode = is_held(old) == is_held(p);
            let paused_step = old.timeline.paused && p.timeline.paused && p.timeline.v == old.timeline.v + 1;
            delta > JUMP || (same_mode && (self.pending.is_some() || paused_step) && delta > EXACT)
        });
        self.last_room = Some(p.clone());
        if moved {
            self.viewer_seek = None;
            self.finish_seek(now_ms, true);
            self.retry_at = now_ms;
            self.burst = 0;
            self.measured_snap = 0.0;
        }
        moved
    }

    pub fn jump(&mut self, room: Option<&Playback>, engine: &EngineSnapshot, now_ms: f64) -> Vec<FollowerCommand> {
        let Some(p) = self.on_room(room).filter(|_| !self.stopped && engine.started) else { return Vec::new() };
        self.observe(p, now_ms);
        self.finish_seek(now_ms, true);
        self.viewer_seek = None;
        self.held_at = None;
        self.burst = 0;
        self.measured_snap = 0.0;
        let mut cmds = Vec::new();
        self.issue_seek(p, engine, now_ms, &mut cmds);
        cmds
    }

    pub fn tick(&mut self, room: Option<&Playback>, engine: &EngineSnapshot, now_ms: f64) -> Vec<FollowerCommand> {
        let mut cmds = Vec::new();
        let Some(p) = self.on_room(room).filter(|_| !self.stopped && engine.started && now_ms.is_finite()) else {
            if !self.stopped {
                self.push_rate(engine, now_ms, true, &mut cmds);
            }
            return cmds;
        };
        let target = p.expected_position(now_ms);
        let duration_known = engine.duration.is_finite() && engine.duration > 0.0;
        if !target.is_finite()
            || !engine.current_time.is_finite()
            || (engine.ended && (!duration_known || target >= engine.duration - 2.0))
        {
            self.push_rate(engine, now_ms, true, &mut cmds);
            return cmds;
        }
        let moved = self.observe(p, now_ms);
        let hold = is_held(p);
        if engine.paused == hold {
            self.synced = true;
            // A newer revision can already agree with the snapshot while the
            // opposite command is still queued in the engine.
            if self.cmd_paused.is_some_and(|(cmd, sent)| cmd == engine.paused || now_ms - sent >= ECHO_MS) {
                self.cmd_paused = None;
            }
        } else if self.cmd_paused.is_none_or(|(cmd, sent)| cmd != hold || now_ms - sent >= ECHO_MS) {
            self.cmd_paused = Some((hold, now_ms));
            cmds.push(if hold { FollowerCommand::Pause } else { FollowerCommand::Play });
        }

        if let Some(vs) = self.viewer_seek {
            self.push_rate(engine, now_ms, true, &mut cmds);
            if (self.is_eager || !engine.buffering) && now_ms - vs >= SEEK_SETTLE_MS {
                self.viewer_seek = None;
                cmds.push(FollowerCommand::Act { paused: None, position: Some(engine.current_time) });
            }
            return cmds;
        }

        if engine.buffering && !hold && self.pending.is_none_or(|s| now_ms - s.sent >= 2_000.0) {
            self.last_stall = Some(now_ms);
        }

        if let Some(seek) = self.pending {
            let elapsed = now_ms - seek.sent;
            let landed = seek.near_target(engine.current_time);
            if engine.buffering || elapsed < SEEK_SETTLE_MS || (!landed && elapsed < SEEK_TIMEOUT_MS) {
                self.push_rate(engine, now_ms, true, &mut cmds);
                return cmds;
            }
            if landed {
                self.measured_snap = (seek.target - engine.current_time).max(0.0);
            }
            if seek.playing && !hold && !engine.paused && landed {
                let took = (elapsed / 1000.0).clamp(0.1, 1.25);
                self.seek_lag = 0.5 * (self.seek_lag + took);
            }
            self.finish_seek(now_ms, false);
            // Start the cooldown on completion, even if the seek itself took 10s.
            let backoff = 1500.0 * f64::from(1 << self.burst.min(5));
            self.retry_at = now_ms + backoff.max(2.0 * elapsed);
            if p.timeline.paused && landed {
                self.held_at = Some(target);
            }
        }

        let drift = engine.current_time - target;
        let due = now_ms >= self.retry_at;
        let jump = if p.timeline.paused {
            if !engine.paused {
                // Wait for our Pause command to land before judging paused frame alignment;
                // seeking mid-play during a rapid toggle storm snaps long-GOP decoders backwards.
                false
            } else {
                let changed = self.held_at.is_none_or(|pos| (pos - target).abs() > EXACT);
                let threshold = if moved { EXACT } else { 0.5 };
                let snapped_in_gop =
                    !moved && self.measured_snap > 0.5 && drift < 0.0 && -drift <= self.measured_snap + 0.5;
                if !engine.buffering && (drift.abs() <= threshold || snapped_in_gop) {
                    self.held_at = Some(target);
                }
                (!snapped_in_gop && changed && drift.abs() > threshold)
                    || !(-SNAP_BEHIND_S..=SNAP_AHEAD_S).contains(&drift)
            }
        } else {
            self.held_at = None;
            let near_end = duration_known && target >= engine.duration - 1.0;
            let threshold = if self.burst == 0 { JUMP } else { (self.measured_snap + 2.0).clamp(JUMP, 14.0) };
            // Temporary buffering/loading holds pause playback without forcing
            // sub-JUMP alignment seeks that wipe recovering buffers.
            !near_end && (!hold && engine.ended || drift.abs() > threshold)
        };
        // A seek of our own comes back as a move of the room to where we are loading already.
        let is_elsewhere = drift.abs() > if hold { EXACT } else { 1.0 };
        let should_seek = if engine.buffering { moved && is_elsewhere } else { jump };
        if should_seek && due {
            self.issue_seek(p, engine, now_ms, &mut cmds);
            return cmds;
        }

        let reset = hold || engine.buffering || engine.paused || engine.ended;
        // Speeding up right after starvation or a cold seek drains the recovering cache
        // and causes a rate flip at every subsequent stall.
        let recovering = drift < 0.0 && self.last_stall.is_some_and(|at| now_ms - at < 20_000.0);
        if reset || recovering || drift.abs() <= IN_SYNC {
            self.nudge = 0;
            if !engine.buffering && !engine.paused && !hold && drift.abs() <= IN_SYNC {
                self.burst = 0;
                self.retry_at = now_ms;
                self.seek_lag = self.seek_lag * 0.95 + 0.4 * 0.05;
            }
        } else if drift.abs() >= NUDGE {
            let dir = if drift > 0.0 { -1 } else { 1 };
            let keep_fast = self.nudge.abs() == 2 && self.nudge.signum() == dir && drift.abs() > 0.50;
            let gear = if drift.abs() >= 1.0 || keep_fast { 2 } else { 1 };
            self.nudge = dir * gear;
        } else if drift * f64::from(self.nudge) > 0.0 {
            self.nudge = 0;
        }
        self.push_rate(engine, now_ms, reset, &mut cmds);
        cmds
    }

    pub fn on_play_pause(
        &mut self,
        room: Option<&Playback>,
        engine: &EngineSnapshot,
        now_ms: f64,
    ) -> Option<FollowerCommand> {
        let p = self.on_room(room).filter(|_| !self.stopped && !engine.ended)?;
        let is_echo = self.cmd_paused.is_some_and(|(cmd, at)| cmd == engine.paused && now_ms - at < ECHO_MS);
        if is_echo || self.cmd_paused.is_some_and(|(_, at)| now_ms - at >= ECHO_MS) {
            self.cmd_paused = None;
        }
        if engine.paused == is_held(p) {
            self.synced = true;
        }
        let near_end =
            engine.duration.is_finite() && engine.duration > 0.0 && engine.current_time >= engine.duration - 1.0;
        (self.synced && !is_echo && engine.paused != p.timeline.paused && engine.paused != is_held(p) && !near_end)
            .then_some(FollowerCommand::Act {
                paused: Some(engine.paused),
                position: (!engine.buffering && engine.current_time.is_finite()).then_some(engine.current_time),
            })
    }

    pub fn on_seeking(&mut self, room: Option<&Playback>, engine: &EngineSnapshot, now_ms: f64) {
        let Some(p) = self.on_room(room).filter(|_| !self.stopped && self.synced) else { return };
        let at = engine.current_time;
        self.echoes.retain(|(_, until)| *until >= now_ms);
        if !at.is_finite()
            || self.pending.is_some_and(|seek| seek.matches(at))
            || self.echoes.iter().any(|(seek, _)| seek.matches(at))
        {
            return;
        }
        let threshold = if is_held(p) { PAUSED_MOVE } else { JUMP };
        if self.viewer_seek.is_some() || (at - p.expected_position(now_ms)).abs() >= threshold {
            self.on_step(room, now_ms);
        }
    }

    pub fn on_step(&mut self, room: Option<&Playback>, now_ms: f64) {
        if !self.stopped && self.synced && self.on_room(room).is_some() {
            self.finish_seek(now_ms, true);
            self.viewer_seek = Some(now_ms);
        }
    }

    fn issue_seek(&mut self, p: &Playback, engine: &EngineSnapshot, now_ms: f64, cmds: &mut Vec<FollowerCommand>) {
        let playing = !is_held(p) && !engine.paused;
        let mut target = p.expected_position(now_ms) + if playing { self.seek_lag } else { 0.0 };
        if !target.is_finite() {
            return;
        }
        if engine.duration.is_finite() && engine.duration > 0.0 {
            target = target.min((engine.duration - 0.5).max(0.0));
        }
        target = target.max(0.0);
        self.nudge = 0;
        self.burst = self.burst.saturating_add(1);
        self.pending = Some(Seek { target, origin: engine.current_time, sent: now_ms, playing });
        self.push_rate(engine, now_ms, true, cmds);
        cmds.push(FollowerCommand::Seek(target));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::{PartyMedia, Timeline};

    fn sample_playback(paused: bool) -> Playback {
        Playback {
            timeline: Timeline {
                v: 1,
                by: "host".into(),
                media: PartyMedia {
                    kind: "movie".into(),
                    meta_id: "tt0000001".into(),
                    video_id: "tt0000001".into(),
                    label: None,
                    hint: None,
                    url: None,
                },
                paused,
                held: false,
                position: 0.0,
                lag: 0.0,
            },
            at_ms: 0.0,
        }
    }

    #[test]
    fn play_pause_works_when_duration_is_zero_and_suppresses_near_end() {
        let mut follower = PartyFollower::new("tt0000001");
        let pb = sample_playback(false);
        let initial = EngineSnapshot {
            current_time: 0.0,
            duration: 0.0,
            paused: false,
            ended: false,
            playback_rate: 1.0,
            started: true,
            buffering: false,
        };
        // First tick marks follower synced when paused state matches room.
        let _ = follower.tick(Some(&pb), &initial, 1000.0);

        // Viewer pauses while duration is still 0.0 (unknown/live): must NOT be treated as near_end.
        let paused_zero_dur = EngineSnapshot { paused: true, ..initial };
        assert_eq!(
            follower.on_play_pause(Some(&pb), &paused_zero_dur, 5000.0),
            Some(FollowerCommand::Act { paused: Some(true), position: Some(0.0) })
        );

        // Viewer pauses within 1s of a real positive duration: suppressed as near_end.
        let paused_near_end = EngineSnapshot { current_time: 119.5, duration: 120.0, paused: true, ..initial };
        assert_eq!(follower.on_play_pause(Some(&pb), &paused_near_end, 6000.0), None);
    }

    #[test]
    fn play_pause_during_buffering_hold_does_not_broadcast_permanent_pause() {
        let mut follower = PartyFollower::new("tt0000001");
        let mut pb = sample_playback(false);
        let playing = EngineSnapshot {
            current_time: 1.0,
            duration: 120.0,
            paused: false,
            ended: false,
            playback_rate: 1.0,
            started: true,
            buffering: false,
        };
        assert!(follower.tick(Some(&pb), &playing, 1000.0).is_empty());

        // Host activates a temporary buffering/loading hold (`held: true, paused: false`).
        pb.timeline.held = true;
        pb.timeline.position = 1.0;
        let cmds = follower.tick(Some(&pb), &playing, 1500.0);
        assert_eq!(cmds, vec![FollowerCommand::Pause]);

        // Delayed pause callback arriving after ECHO_MS (1500ms) must NOT turn the hold into a permanent pause.
        let paused = EngineSnapshot { paused: true, ..playing };
        assert_eq!(follower.on_play_pause(Some(&pb), &paused, 1500.0 + ECHO_MS + 500.0), None);

        // Even if the player was already paused before tick observed `held: true` (no echo recorded),
        // on_play_pause must still not emit a manual pause while held.
        let mut follower2 = PartyFollower::new("tt0000001");
        let _ = follower2.tick(Some(&pb), &paused, 2000.0);
        assert_eq!(follower2.on_play_pause(Some(&pb), &paused, 2100.0), None);

        // Once the hold clears (`held: false, paused: false`), a manual local pause broadcasts normally.
        pb.timeline.held = false;
        let _ = follower.tick(Some(&pb), &playing, 4000.0);
        assert_eq!(
            follower.on_play_pause(Some(&pb), &paused, 6000.0),
            Some(FollowerCommand::Act { paused: Some(true), position: Some(1.0) })
        );
    }

    fn engine() -> EngineSnapshot {
        EngineSnapshot {
            current_time: 0.0,
            duration: 240.0,
            paused: false,
            ended: false,
            playback_rate: 1.0,
            started: true,
            buffering: false,
        }
    }

    #[test]
    fn cold_seek_supersession_and_delayed_keyframe_callbacks_are_local() {
        let mut f = PartyFollower::new("tt0000001");
        let mut pb = sample_playback(false);
        let mut e = engine();
        pb.timeline.position = 46.0;
        assert!(matches!(f.tick(Some(&pb), &e, 0.0).as_slice(), [FollowerCommand::Seek(_)]));
        e.buffering = true;
        pb.timeline.v += 1;
        pb.timeline.position = 100.0;
        let cmds = f.tick(Some(&pb), &e, 250.0);
        assert!(matches!(cmds.as_slice(), [FollowerCommand::Seek(t)] if *t > 100.0));
        for (now, pos) in [(500.0, 0.0), (10_000.0, 42.5), (10_250.0, 97.0)] {
            e.current_time = pos;
            f.on_seeking(Some(&pb), &e, now);
            assert!(f.viewer_seek.is_none());
        }
        e.buffering = false;
        let cmds = f.tick(Some(&pb), &e, 10_500.0);
        assert!(!cmds.iter().any(|c| matches!(c, FollowerCommand::Seek(_) | FollowerCommand::Act { .. })));
        assert!(f.seek_lag <= 1.25);
        f.on_seeking(Some(&pb), &e, 11_000.0);
        assert!(f.viewer_seek.is_none());
        let lag = f.seek_lag;
        e.current_time = 175.0;
        e.buffering = true;
        f.on_seeking(Some(&pb), &e, 11_250.0);
        assert!(f.tick(Some(&pb), &e, 16_000.0).is_empty());
        e.buffering = false;
        assert_eq!(f.tick(Some(&pb), &e, 17_000.0), vec![FollowerCommand::Act { paused: None, position: Some(175.0) }]);
        assert_eq!(f.seek_lag, lag);
    }

    #[test]
    fn pause_ack_is_consumed_and_rapid_user_toggles_survive() {
        let mut f = PartyFollower::new("tt0000001");
        let mut pb = sample_playback(true);
        let mut e = engine();
        assert_eq!(f.tick(Some(&pb), &e, 0.0), vec![FollowerCommand::Pause]);
        assert!(f.tick(Some(&pb), &e, 500.0).is_empty());
        e.paused = true;
        assert_eq!(f.on_play_pause(Some(&pb), &e, 550.0), None);
        e.paused = false;
        assert!(matches!(
            f.on_play_pause(Some(&pb), &e, 600.0),
            Some(FollowerCommand::Act { paused: Some(false), .. })
        ));
        pb.timeline.paused = false;
        e.paused = true;
        assert!(matches!(f.on_play_pause(Some(&pb), &e, 650.0), Some(FollowerCommand::Act { paused: Some(true), .. })));
    }

    #[test]
    fn nudge_hysteresis_cleanup_and_duration_limit() {
        let mut f = PartyFollower::new("tt0000001");
        let mut pb = sample_playback(false);
        let mut e = engine();
        e.current_time = 0.36;
        assert_eq!(f.tick(Some(&pb), &e, 0.0), vec![FollowerCommand::SetRate(0.97)]);
        e.playback_rate = 0.97;
        assert!(f.tick(Some(&pb), &e, 100.0).is_empty());
        e.buffering = true;
        assert_eq!(f.tick(Some(&pb), &e, 150.0), vec![FollowerCommand::SetRate(1.0)]);
        e.playback_rate = f64::NAN;
        assert_eq!(f.tick(None, &e, 200.0), vec![FollowerCommand::SetRate(1.0)]);
        pb.timeline.position = 250.0;
        assert_eq!(f.jump(Some(&pb), &e, 250.0), vec![FollowerCommand::SetRate(1.0), FollowerCommand::Seek(239.5)]);
        e.duration = 0.3;
        assert_eq!(f.jump(Some(&pb), &e, 300.0).last(), Some(&FollowerCommand::Seek(0.0)));
    }

    #[test]
    fn paused_keyframe_snap_does_not_retry_or_train_lag() {
        let mut f = PartyFollower::new("tt0000001");
        let mut pb = sample_playback(true);
        pb.timeline.position = 39.9;
        let mut e = EngineSnapshot { paused: true, ..engine() };
        let lag = f.seek_lag;
        assert_eq!(f.tick(Some(&pb), &e, 0.0), vec![FollowerCommand::Seek(39.9)]);
        e.current_time = 36.0;
        f.on_seeking(Some(&pb), &e, 10_000.0);
        for t in [10_000.0, 20_000.0, 30_000.0] {
            assert!(f.tick(Some(&pb), &e, t).is_empty());
        }
        assert_eq!(f.seek_lag, lag);
    }

    #[test]
    fn ten_second_gop_snap_echo_immunity_two_gear_nudge_dwell_and_conditional_cmd_paused() {
        let mut f = PartyFollower::new("tt0000001");
        let mut pb = sample_playback(false);
        pb.timeline.position = 189.0;
        let mut e = engine();
        // Synced first at 189.0, then jump triggers seek to ~189.4; decoder snaps back 9.4s to 180.0 (10s GOP).
        e.current_time = 10.0;
        let cmds = f.tick(Some(&pb), &e, 0.0);
        assert!(matches!(cmds.as_slice(), [FollowerCommand::Seek(t)] if (*t - 189.4).abs() < 0.1));
        // Mid-seek keyframe callback at 180.0 (within [target - 12.0, target + 1.5]) must NOT register as viewer_seek.
        e.buffering = true;
        e.current_time = 180.0;
        f.on_seeking(Some(&pb), &e, 200.0);
        assert!(f.viewer_seek.is_none());
        // Seek settles cleanly at 500ms (!buffering) -> finishes immediately (does not wait 12s), records ~9.4s snap,
        // raises re-seek threshold so 9.4s GOP offset is absorbed by 1.08x rate nudge instead of re-seeking!
        e.buffering = false;
        let cmds = f.tick(Some(&pb), &e, 500.0);
        assert_eq!(cmds, vec![FollowerCommand::SetRate(1.08)]);
        assert!(f.measured_snap >= 9.0);
        e.playback_rate = 1.08;
        // Within RATE_DWELL_MS (2000ms), small drift change must NOT flip rate early.
        e.current_time = 189.6; // ~0.4s behind at t=1000ms -> would be 1.03x if dwell didn't hold
        assert!(f.tick(Some(&pb), &e, 1000.0).is_empty());
        // After RATE_DWELL_MS, drift <= 0.50s downshifts smoothly to gear 1 (1.03x) for 0.35..0.50s drift.
        e.current_time = 191.15; // target at t=2600ms is 191.6 -> drift = -0.45s
        assert_eq!(f.tick(Some(&pb), &e, 2600.0), vec![FollowerCommand::SetRate(1.03)]);
        e.playback_rate = 1.03;
        // Within IN_SYNC (0.12s) after dwell, returns to 1.0x.
        e.current_time = 193.95; // target at t=5000ms is 194.0 -> drift = -0.05s
        assert_eq!(f.tick(Some(&pb), &e, 5000.0), vec![FollowerCommand::SetRate(1.0)]);

        // Conditional cmd_paused consumption: opposite event must NOT consume queued Pause echo.
        let mut f2 = PartyFollower::new("tt0000001");
        let mut pb2 = sample_playback(false);
        let mut e2 = engine();
        assert!(f2.tick(Some(&pb2), &e2, 0.0).is_empty());
        pb2.timeline.paused = true;
        assert_eq!(f2.tick(Some(&pb2), &e2, 250.0), vec![FollowerCommand::Pause]);
        // Opposite event (paused=false) arrives while Pause is queued -> must NOT consume cmd_paused!
        let _ = f2.on_play_pause(Some(&pb2), &e2, 300.0);
        // Queued Pause echo arrives 50ms later -> still recognized as echo (returns None).
        e2.paused = true;
        assert_eq!(f2.on_play_pause(Some(&pb2), &e2, 350.0), None);
    }
}
