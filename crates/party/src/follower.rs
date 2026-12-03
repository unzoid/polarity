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

#[derive(Debug, Clone)]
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

impl PartyFollower {
    pub fn new(video_id: impl Into<String>) -> Self {
        Self {
            video_id: video_id.into(),
            synced: false,
            cmd_paused: None,
            cmd_paused_at: 0.0,
            cmd_seek_at: 0.0,
            cmd_seek_to: f64::NAN,
            seek_lag: 0.5,
            seek_sent: None,
            viewer_seek: None,
            held_at: None,
            stopped: false,
        }
    }

    pub fn video_id(&self) -> &str {
        &self.video_id
    }

    fn on_room<'a>(&self, room: Option<&'a Playback>) -> Option<&'a Playback> {
        let p = room?;
        (p.timeline.media.video_id == self.video_id).then_some(p)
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
        let Some(p) = self.on_room(room) else {
            return Vec::new();
        };
        if self.stopped || !engine.started {
            return Vec::new();
        }
        self.seek_sent = None;
        self.viewer_seek = None;
        self.held_at = None;
        let mut cmds = Vec::new();
        if (engine.playback_rate - 1.0).abs() > 1e-6 {
            cmds.push(FollowerCommand::SetRate(1.0));
        }
        let hold = p.timeline.paused || p.timeline.held;
        let target = if hold { p.timeline.position } else { p.expected_position(now_ms) + self.seek_lag };
        self.issue_seek(target, now_ms, &mut cmds);
        cmds
    }

    pub fn tick(&mut self, room: Option<&Playback>, engine: &EngineSnapshot, now_ms: f64) -> Vec<FollowerCommand> {
        let Some(p) = self.on_room(room) else {
            return Vec::new();
        };
        if self.stopped || !engine.started || engine.ended {
            return Vec::new();
        }
        let mut cmds = Vec::new();
        let hold = p.timeline.paused || p.timeline.held;
        if engine.paused != hold {
            self.cmd_paused = Some(hold);
            self.cmd_paused_at = now_ms;
            cmds.push(if hold { FollowerCommand::Pause } else { FollowerCommand::Play });
        } else {
            self.synced = true;
        }

        if let Some(vs) = self.viewer_seek {
            if now_ms - vs < SEEK_SETTLE_MS {
                return cmds;
            }
            self.viewer_seek = None;
            self.seek_sent = Some(now_ms);
            cmds.push(FollowerCommand::Act { paused: None, position: Some(engine.current_time) });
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
            if (engine.playback_rate - 1.0).abs() > 1e-6 {
                cmds.push(FollowerCommand::SetRate(1.0));
            }
            let moved = self.held_at.is_some_and(|h| (p.timeline.position - h).abs() > f64::EPSILON);
            self.held_at = Some(p.timeline.position);
            let tol = if moved { EXACT } else { 0.5 };
            if (engine.current_time - p.timeline.position).abs() > tol {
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
            if (engine.playback_rate - 1.0).abs() > 1e-6 {
                cmds.push(FollowerCommand::SetRate(1.0));
            }
            self.issue_seek(target + self.seek_lag, now_ms, &mut cmds);
        } else if drift.abs() > NUDGE {
            let desired = if drift > 0.0 { 0.95 } else { 1.05 };
            if (engine.playback_rate - desired).abs() > 1e-6 {
                cmds.push(FollowerCommand::SetRate(desired));
            }
        } else if drift.abs() < IN_SYNC && (engine.playback_rate - 1.0).abs() > 1e-6 {
            cmds.push(FollowerCommand::SetRate(1.0));
        }

        cmds
    }

    pub fn on_play_pause(
        &mut self,
        room: Option<&Playback>,
        engine: &EngineSnapshot,
        now_ms: f64,
    ) -> Option<FollowerCommand> {
        if self.stopped || !self.synced || engine.ended {
            return None;
        }
        let p = self.on_room(room)?;
        if self.cmd_paused == Some(engine.paused) && now_ms - self.cmd_paused_at < ECHO_MS {
            return None;
        }
        if engine.paused == p.timeline.paused {
            return None;
        }
        if engine.duration.is_finite() && engine.current_time >= engine.duration - 1.0 {
            return None;
        }
        Some(FollowerCommand::Act { paused: Some(engine.paused), position: Some(engine.current_time) })
    }

    pub fn on_seeking(&mut self, room: Option<&Playback>, engine: &EngineSnapshot, now_ms: f64) {
        if self.stopped || !self.synced {
            return;
        }
        let Some(p) = self.on_room(room) else {
            return;
        };
        if now_ms - self.cmd_seek_at < ECHO_MS && (engine.current_time - self.cmd_seek_to).abs() < PAUSED_MOVE {
            return;
        }
        let hold = p.timeline.paused || p.timeline.held;
        let threshold = if hold { PAUSED_MOVE } else { JUMP };
        if self.viewer_seek.is_none() && (engine.current_time - p.expected_position(now_ms)).abs() < threshold {
            return;
        }
        self.viewer_seek = Some(now_ms);
    }

    pub fn on_step(&mut self, room: Option<&Playback>, now_ms: f64) {
        if !self.stopped && self.synced && self.on_room(room).is_some() {
            self.viewer_seek = Some(now_ms);
        }
    }

    fn issue_seek(&mut self, target: f64, now_ms: f64, cmds: &mut Vec<FollowerCommand>) {
        if self.seek_sent.is_some() {
            return;
        }
        self.cmd_seek_at = now_ms;
        self.seek_sent = Some(now_ms);
        self.cmd_seek_to = target;
        cmds.push(FollowerCommand::Seek(target));
    }
}
