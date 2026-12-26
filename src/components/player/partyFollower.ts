import type { Playback } from "../../lib/party";
import type { MediaLike } from "./mpvMedia";
import { watch } from "../../lib/playback/watchLog";

const IN_SYNC = 0.1;
const NUDGE = 0.35;
export const JUMP = 2.4;
const GOP_SNAP_S = 12;
const RATE_DWELL_MS = 2000;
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
  let stopped = false, synced = false, initialSynced = false;
  let cmdPaused: { paused: boolean; at: number } | null = null;
  let pending: { target: number; at: number; playing: boolean; version: Playback } | null = null;
  let echo: { target: number; until: number } | null = null;
  let viewerSeek: number | null = null;
  let pausedSince: number | null = null;
  let holdSince: number | null = null;
  let holdLag = 0;
  let bufferingSince: number | null = null;
  let heldSeek: { position: number; landed?: number } | null = null;
  let seekLag = 0.5, nextJump = 0, jumps = 0, rateAt = -Infinity, recoveringUntil = 0;
  let previous: Playback | null = null;

  const onRoom = () => {
    const p = d.room();
    return p && p.media.videoId === d.videoId ? p : null;
  };
  const viewer = () => (!stopped && synced ? onRoom() : null);
  const knownDuration = () => Number.isFinite(m.duration) && m.duration > 0;
  const setRate = (r: number) => {
    if (m.playbackRate === r) return;
    m.playbackRate = r;
    rateAt = d.now();
  };
  const reset = () => {
    pending = echo = cmdPaused = previous = null;
    pausedSince = holdSince = bufferingSince = heldSeek = viewerSeek = null;
    holdLag = 0;
    initialSynced = false;
    seekLag = 0.5;
    nextJump = jumps = recoveringUntil = 0;
    setRate(1);
  };

  function seek(p: Playback, to?: number) {
    const playing = !p.paused && !p.held;
    const wanted = to ?? (playing ? d.expected(p) + seekLag : p.position);
    const target = Math.max(0, knownDuration() ? Math.min(wanted, m.duration - 0.5) : wanted);
    if (!Number.isFinite(target)) return;
    if (!playing) heldSeek = { position: p.position };
    pending = { at: d.now(), target, playing, version: p };
    watch(`watch party: catching up, seek to ${target.toFixed(1)} s`);
    m.currentTime = target;
  }

  function command(paused: boolean) {
    if (m.paused === paused || (cmdPaused?.paused === paused && d.now() - cmdPaused.at < ECHO_MS)) return;
    cmdPaused = { paused, at: d.now() };
    watch(`watch party: ${paused ? "pause" : "play"}`);
    if (paused) m.pause();
    else m.play().catch(() => {});
  }

  function tick() {
    const p = onRoom();
    if (stopped || !p || !d.started()) return;
    const hold = p.paused || p.held, now = d.now(), target = d.expected(p);
    if (m.ended) {
      const end = knownDuration() ? m.duration : m.currentTime;
      if (target < end - 1 && !pending && !d.buffering()) seek(p);
      return;
    }
    command(hold);
    if (m.paused === hold) synced = true;
    if (p.paused && !p.held) pausedSince ??= now;
    else pausedSince = null;
    if (hold) {
      if (holdSince == null) {
        holdSince = now;
        const freshHold = !!previous && !previous.held && !previous.paused && p.held && !p.paused;
        holdLag = freshHold ? Math.max(0, Math.min(1.5, (now - p.at) / 1000)) : 0;
      }
    } else {
      holdSince = null;
      holdLag = 0;
    }
    if (viewerSeek != null) {
      if (d.buffering() || now - viewerSeek < SEEK_SETTLE_MS) return;
      viewerSeek = heldSeek = null;
      d.act({ position: m.currentTime });
      return;
    }
    if (d.buffering()) {
      if (!pending) {
        bufferingSince ??= now;
        if (now - bufferingSince >= 2000) recoveringUntil = now + 6000;
      }
      return;
    }
    bufferingSince = null;
    if (pending) {
      const elapsed = now - pending.at;
      if (elapsed < SEEK_SETTLE_MS) return;
      echo = { target: pending.target, until: now + ECHO_MS };
      const snapDist = pending.target - m.currentTime;
      const snapped = snapDist > 0.5;
      if (snapped) {
        recoveringUntil = now + 6000;
        nextJump = Math.max(nextJump, recoveringUntil);
      }
      if (pending.playing && !hold && p.v === pending.version.v && p.by === pending.version.by) {
        // A cold seek gives little information about the next cache hit. Learn fast
        // recoveries quickly, and start backoff only once the player can advance.
        const sample = Math.min(1.5, elapsed / 1000);
        seekLag += (sample - seekLag) * (sample < seekLag ? 0.8 : 0.35);
        jumps++;
        if (elapsed > 2000) recoveringUntil = now + 6000;
        if (elapsed > 2000 || jumps > 1 || snapDist > JUMP) {
          nextJump = now + Math.min(JUMP_BACKOFF_MAX_MS, JUMP_COOLDOWN_MS * 2 ** Math.max(0, jumps - (snapDist > JUMP ? 1 : 2)));
        } else nextJump = now + (snapped ? 6000 : 1000);
      }
      if (!pending.playing && heldSeek && m.currentTime <= p.position + PAUSED_MOVE) heldSeek.landed = m.currentTime;
      pending = null;
    }
    // A real discontinuity can bypass backoff. Metadata, holds and heartbeats can't.
    if (previous && (p.v !== previous.v || p.by !== previous.by) &&
        Math.abs(target - d.expected(previous)) > (p.paused !== previous.paused || p.held !== previous.held ? 5 : JUMP)) {
      nextJump = jumps = 0;
      heldSeek = null;
    }
    const stepped = pausedSince != null && now - pausedSince > 1000 && previous?.paused &&
      !previous.held && p.v === previous.v + 1 && p.position !== previous.position;
    previous = p;
    if (hold) {
      // A paused decoder may always land on the same preceding keyframe.
      const repeated = heldSeek?.position === p.position &&
        heldSeek.landed != null && Math.abs(heldSeek.landed - m.currentTime) < PAUSED_MOVE;
      // Play/pause commands take effect immediately. Wait out short transitions
      // before correcting the small distance played in transit. During temporary
      // buffering/loading holds, account for the one-way transit offset so
      // high-latency peers resume on time without a backward-then-forward seek pair.
      if (p.paused) {
        initialSynced = true;
        const gap = Math.abs(m.currentTime - p.position);
        if (!repeated && (stepped || gap > 5 || now - holdSince! >= 1500) && gap > (stepped ? EXACT : 0.5)) seek(p);
      } else {
        const holdTarget = p.position + holdLag;
        const ahead = m.currentTime - holdTarget;
        const gap = Math.abs(m.currentTime - p.position);
        const wait = ahead > 1.8 ? 0 : ahead > 1.5 ? 500 : 1500;
        const alignOpen = !initialSynced && gap > 1.0 && now - holdSince! >= 1500;
        if (now - holdSince! >= 1500) initialSynced = true;
        if (!repeated && (gap > 5 || alignOpen || (now - holdSince! >= wait && ahead > 1.0))) seek(p, alignOpen ? p.position : holdTarget);
      }
      return;
    }
    heldSeek = null;
    if (knownDuration() && target >= m.duration - 1) { setRate(1); return; }
    const drift = m.currentTime - target;
    const gap = Math.abs(drift);
    const jumpAt = !initialSynced ? 2.0 : now < recoveringUntil ? 3.5 : JUMP;
    initialSynced = true;
    if (gap > jumpAt && now >= nextJump) {
      seek(p);
    } else if (now - rateAt >= RATE_DWELL_MS) {
      if (gap >= NUDGE) {
        const speed = gap >= 1 || (Math.abs(m.playbackRate - 1) > 0.05 && gap > 0.5) ? 0.08 : 0.03;
        setRate(1 - Math.sign(drift) * speed);
      } else if (gap <= IN_SYNC || (m.playbackRate - 1) * drift > 0) {
        setRate(1);
        if (gap <= IN_SYNC) jumps = nextJump = 0;
      }
    }
  }

  function onPlayPause() {
    const isEcho = cmdPaused?.paused === m.paused && d.now() - cmdPaused.at < ECHO_MS;
    cmdPaused = null;
    const p = viewer();
    if (!p || isEcho || m.ended || p.held || m.paused === p.paused) return;
    if (knownDuration() && m.currentTime >= m.duration - 1) return;
    d.act({ paused: m.paused, position: m.currentTime });
  }

  function markViewerSeek() {
    pending = echo = null;
    viewerSeek = d.now();
  }
  function onSeeking() {
    const p = viewer();
    if (!p) return;
    const commanded = pending ?? (echo && d.now() < echo.until ? echo : null);
    const snap = commanded ? commanded.target - m.currentTime : NaN;
    if (viewerSeek == null && commanded && snap >= -(p.paused || p.held ? PAUSED_MOVE : 0.5) && snap <= GOP_SNAP_S) return;
    if (viewerSeek == null && Math.abs(m.currentTime - d.expected(p)) < (p.paused || p.held ? PAUSED_MOVE : JUMP)) return;
    markViewerSeek();
  }

  return {
    tick,
    onPlayPause,
    onSeeking,
    onStep: () => { if (viewer()) markViewerSeek(); },
    restart: () => { synced = false; reset(); },
    jump() {
      const p = onRoom();
      if (stopped || !p || !d.started()) return;
      reset();
      seek(p);
    },
    stop: () => { stopped = true; reset(); },
  };
}
