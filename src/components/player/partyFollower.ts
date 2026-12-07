import type { Playback } from "../../lib/party";
import type { MediaLike } from "./mpvMedia";
import { watch } from "../../lib/playback/watchLog";

const IN_SYNC = 0.12;
const NUDGE = 0.3;
export const JUMP = 2;
const STALL_JUMP_THRESHOLD = 6;
const JUMP_WINDOW_MS = 20_000;
const JUMP_BURST_LIMIT = 2;
const JUMP_COOLDOWN_MS = 8_000;
const JUMP_BACKOFF_MAX_MS = 30_000;
const ECHO_MS = 1500;
const PAUSED_MOVE = 0.25;
const EXACT = 0.005;
export const SEEK_SETTLE_MS = 300;
export const FOLLOW_MS = 250;
export const FRAME_STEP_EVENT = "framestep";

const BUFFERING_SHOWN_MS = 1000;
export const START_GRACE_MS = 2000;
export const START_BUFFER_MS = 3000;
export const stallShownAfter = (sinceStart: number) => (sinceStart < START_GRACE_MS ? START_BUFFER_MS : BUFFERING_SHOWN_MS);

export interface FollowerDeps {
  media: MediaLike;
  videoId: string;
  room: () => Playback | null;
  act: (patch: { paused?: boolean; position?: number }) => void;
  expected: (p: Playback) => number;
  now: () => number;
  started: () => boolean;
  buffering: () => boolean;
}

/** Keeps a player on the watch party's timeline and translates local controls into room actions. */
export function createPartyFollower(d: FollowerDeps) {
  const { media: m } = d;
  let synced = false;
  let commanded = { paused: null as boolean | null, at: 0, seekAt: 0, seekTo: NaN };
  let seekLag = 0.5;
  let seekSent: number | null = null;
  let viewerSeek: number | null = null;
  let heldAt: number | null = null;
  let stopped = false;
  let jumpTimes: number[] = [];
  let jumpCooldownUntil = 0;
  let lastJumpVersion = -1;
  let consecutiveJumps = 0;
  let sawBuffering = false;

  const resetJumpHysteresis = () => {
    jumpTimes = [];
    jumpCooldownUntil = 0;
    lastJumpVersion = -1;
    consecutiveJumps = 0;
    sawBuffering = false;
  };

  const onRoom = () => {
    const p = d.room();
    return p && p.media.videoId === d.videoId ? p : null;
  };
  const viewer = () => (!stopped && synced ? onRoom() : null);
  const setRate = (r: number) => { if (m.playbackRate !== r) m.playbackRate = r; };

  const seek = (t: number) => {
    if (seekSent != null) return;
    commanded.seekAt = seekSent = d.now();
    commanded.seekTo = t;
    watch(`watch party: catching up, seek to ${t.toFixed(1)} s`);
    m.currentTime = t;
  };

  const command = (paused: boolean) => {
    if (m.paused === paused) return;
    commanded = { ...commanded, paused, at: d.now() };
    watch(`watch party: ${paused ? "pause" : "play"}`);
    if (paused) m.pause();
    else m.play().catch(() => {});
  };

  function tick() {
    const p = onRoom();
    if (stopped || !p || !d.started() || m.ended) return;
    const hold = p.paused || p.held;
    command(hold);
    if (m.paused === hold) synced = true;
    const now = d.now();
    if (viewerSeek != null) {
      if (now - viewerSeek < SEEK_SETTLE_MS) return;
      viewerSeek = null;
      seekSent = now;
      d.act({ position: m.currentTime });
      return;
    }
    if (seekSent != null) {
      if (d.buffering() || now - seekSent < 300) return;
      seekLag = Math.min(8, Math.max(0.2, seekLag * 0.5 + ((now - seekSent) / 1000) * 0.5));
      seekSent = null;
    }
    if (d.buffering()) {
      sawBuffering = true;
      return;
    }
    if (hold) {
      setRate(1);
      const moved = heldAt != null && p.position !== heldAt;
      heldAt = p.position;
      if (Math.abs(m.currentTime - p.position) > (moved ? EXACT : 0.5)) seek(p.position);
      return;
    }
    heldAt = null;
    if (lastJumpVersion !== -1 && p.v !== lastJumpVersion) resetJumpHysteresis();
    const target = d.expected(p);
    if (Number.isFinite(m.duration) && m.duration > 0 && target >= m.duration - 1) return;
    const drift = m.currentTime - target;
    jumpTimes = jumpTimes.filter((t) => now - t < JUMP_WINDOW_MS);
    const jumpThreshold = (sawBuffering && jumpTimes.length > 0) || now < jumpCooldownUntil ? STALL_JUMP_THRESHOLD : JUMP;
    if (Math.abs(drift) > jumpThreshold) {
      if (now < jumpCooldownUntil) {
        setRate(drift > 0 ? 0.95 : 1.05);
      } else {
        setRate(1);
        jumpTimes.push(now);
        lastJumpVersion = p.v;
        sawBuffering = false;
        if (jumpTimes.length >= JUMP_BURST_LIMIT) {
          consecutiveJumps += 1;
          jumpCooldownUntil = now + Math.min(JUMP_BACKOFF_MAX_MS, JUMP_COOLDOWN_MS * 2 ** (consecutiveJumps - 1));
        } else {
          consecutiveJumps = 0;
        }
        seek(target + seekLag);
      }
    } else if (Math.abs(drift) > NUDGE) {
      setRate(drift > 0 ? 0.95 : 1.05);
    } else if (Math.abs(drift) < IN_SYNC) {
      setRate(1);
      consecutiveJumps = 0;
      sawBuffering = false;
    }
  }

  function onPlayPause() {
    const p = viewer();
    if (!p || m.ended) return;
    if (m.paused === commanded.paused && d.now() - commanded.at < ECHO_MS) return;
    if (m.paused === p.paused) return;
    if (Number.isFinite(m.duration) && m.currentTime >= m.duration - 1) return;
    d.act({ paused: m.paused, position: m.currentTime });
  }

  function onSeeking() {
    const p = viewer();
    if (!p) return;
    if (d.now() - commanded.seekAt < ECHO_MS && Math.abs(m.currentTime - commanded.seekTo) < PAUSED_MOVE) return;
    const hold = p.paused || p.held;
    if (viewerSeek == null && Math.abs(m.currentTime - d.expected(p)) < (hold ? PAUSED_MOVE : JUMP)) return;
    viewerSeek = d.now();
  }

  return {
    tick,
    onPlayPause,
    onSeeking,
    onStep: () => { if (viewer()) viewerSeek = d.now(); },
    restart: () => { synced = false; viewerSeek = null; resetJumpHysteresis(); },
    jump() {
      const p = onRoom();
      if (stopped || !p || !d.started()) return;
      seekSent = viewerSeek = heldAt = null;
      resetJumpHysteresis();
      setRate(1);
      seek(p.paused || p.held ? p.position : d.expected(p) + seekLag);
    },
    stop: () => { stopped = true; setRate(1); },
  };
}
