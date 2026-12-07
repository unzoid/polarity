//! Player follower sync engine (`src/components/player/partyFollower.ts`).
//! Keeps a player engine aligned with the watch party timeline via pause/play, subtle speed nudges
//! (0.95x / 1.05x), and seek-lag-compensated jumps, while recognizing local viewer actions.

use crate::room::Playback;

/// Within this drift (s), leave playback rate at 1.0.
pub const IN_SYNC: f64 = 0.12;
/// Beyond this drift (s), nudge playback rate slightly (0.95 / 1.05).
pub const NUDGE: f64 = 0.3;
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

#[derive(Debug, Clone, Default)]
pub struct PartyFollower {
    video_id: String,
    synced: bool,
    cmd_paused: Option<bool>,
    cmd_paused_at: f64,
    cmd_seek_at: f64,
    cmd_seek_to: f64,
    seek_lag: f64,
    seek_sent: Option<f64>,
    viewer_seek: Option<f64>,
    held_at: Option<f64>,
    stopped: bool,
}

fn push_rate(engine: &EngineSnapshot, desired: f64, cmds: &mut Vec<FollowerCommand>) {
    if (engine.playback_rate - desired).abs() > 1e-6 {
        cmds.push(FollowerCommand::SetRate(desired));
    }
}

fn is_held(p: &Playback) -> bool {
    p.timeline.paused || p.timeline.held
}

impl PartyFollower {
    pub fn new(video_id: impl Into<String>) -> Self {
        Self { video_id: video_id.into(), cmd_seek_to: f64::NAN, seek_lag: 0.5, ..Default::default() }
    }

    pub fn video_id(&self) -> &str {
        &self.video_id
    }

    fn on_room<'a>(&self, room: Option<&'a Playback>) -> Option<&'a Playback> {
        room.filter(|p| p.timeline.media.video_id == self.video_id)
    }

    pub fn restart(&mut self) {
        self.synced = false;
        self.viewer_seek = None;
    }

    pub fn stop(&mut self) -> Vec<FollowerCommand> {
        self.stopped = true;
        vec![FollowerCommand::SetRate(1.0)]
    }

    pub fn jump(&mut self, room: Option<&Playback>, engine: &EngineSnapshot, now_ms: f64) -> Vec<FollowerCommand> {
        let Some(p) = self.on_room(room).filter(|_| !self.stopped && engine.started) else { return Vec::new() };
        self.seek_sent = None;
        self.viewer_seek = None;
        self.held_at = None;
        let mut cmds = Vec::new();
        push_rate(engine, 1.0, &mut cmds);
        let target = if is_held(p) { p.timeline.position } else { p.expected_position(now_ms) + self.seek_lag };
        self.issue_seek(target, now_ms, &mut cmds);
        cmds
    }

    pub fn tick(&mut self, room: Option<&Playback>, engine: &EngineSnapshot, now_ms: f64) -> Vec<FollowerCommand> {
        let Some(p) = self.on_room(room).filter(|_| !self.stopped && engine.started && !engine.ended) else {
            return Vec::new();
        };
        let mut cmds = Vec::new();
        let hold = is_held(p);
        if engine.paused != hold {
            self.cmd_paused = Some(hold);
            self.cmd_paused_at = now_ms;
            cmds.push(if hold { FollowerCommand::Pause } else { FollowerCommand::Play });
        } else {
            self.synced = true;
        }

        if let Some(vs) = self.viewer_seek {
            if now_ms - vs >= SEEK_SETTLE_MS {
                self.viewer_seek = None;
                self.seek_sent = Some(now_ms);
                cmds.push(FollowerCommand::Act { paused: None, position: Some(engine.current_time) });
            }
            return cmds;
        }

        if let Some(sent) = self.seek_sent {
            if engine.buffering || now_ms - sent < 300.0 {
                return cmds;
            }
            let took = (now_ms - sent) / 1000.0;
            self.seek_lag = (self.seek_lag * 0.5 + took * 0.5).clamp(0.2, 8.0);
            self.seek_sent = None;
        }

        if engine.buffering {
            return cmds;
        }

        if hold {
            push_rate(engine, 1.0, &mut cmds);
            let moved = self
                .held_at
                .replace(p.timeline.position)
                .is_some_and(|h| (p.timeline.position - h).abs() > f64::EPSILON);
            if (engine.current_time - p.timeline.position).abs() > if moved { EXACT } else { 0.5 } {
                self.issue_seek(p.timeline.position, now_ms, &mut cmds);
            }
            return cmds;
        }

        self.held_at = None;
        let target = p.expected_position(now_ms);
        if engine.duration.is_finite() && engine.duration > 0.0 && target >= engine.duration - 1.0 {
            return cmds;
        }
        let drift = engine.current_time - target;
        if drift.abs() > JUMP {
            push_rate(engine, 1.0, &mut cmds);
            self.issue_seek(target + self.seek_lag, now_ms, &mut cmds);
        } else if drift.abs() > NUDGE {
            push_rate(engine, if drift > 0.0 { 0.95 } else { 1.05 }, &mut cmds);
        } else if drift.abs() < IN_SYNC {
            push_rate(engine, 1.0, &mut cmds);
        }
        cmds
    }

    pub fn on_play_pause(
        &mut self,
        room: Option<&Playback>,
        engine: &EngineSnapshot,
        now_ms: f64,
    ) -> Option<FollowerCommand> {
        let p = self.on_room(room).filter(|_| !self.stopped && self.synced && !engine.ended)?;
        let is_echo = self.cmd_paused == Some(engine.paused) && now_ms - self.cmd_paused_at < ECHO_MS;
        let near_end =
            engine.duration.is_finite() && engine.duration > 0.0 && engine.current_time >= engine.duration - 1.0;
        (!is_echo && engine.paused != p.timeline.paused && engine.paused != is_held(p) && !near_end)
            .then_some(FollowerCommand::Act { paused: Some(engine.paused), position: Some(engine.current_time) })
    }

    pub fn on_seeking(&mut self, room: Option<&Playback>, engine: &EngineSnapshot, now_ms: f64) {
        let Some(p) = self.on_room(room).filter(|_| !self.stopped && self.synced) else { return };
        if now_ms - self.cmd_seek_at < ECHO_MS && (engine.current_time - self.cmd_seek_to).abs() < PAUSED_MOVE {
            return;
        }
        let threshold = if is_held(p) { PAUSED_MOVE } else { JUMP };
        if self.viewer_seek.is_some() || (engine.current_time - p.expected_position(now_ms)).abs() >= threshold {
            self.viewer_seek = Some(now_ms);
        }
    }

    pub fn on_step(&mut self, room: Option<&Playback>, now_ms: f64) {
        if !self.stopped && self.synced && self.on_room(room).is_some() {
            self.viewer_seek = Some(now_ms);
        }
    }

    fn issue_seek(&mut self, target: f64, now_ms: f64, cmds: &mut Vec<FollowerCommand>) {
        if self.seek_sent.is_none() {
            self.cmd_seek_at = now_ms;
            self.seek_sent = Some(now_ms);
            self.cmd_seek_to = target;
            cmds.push(FollowerCommand::Seek(target));
        }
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
}
