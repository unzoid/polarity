// The simulated watch party the party tests run on (#155, #156): each member a
// real room (room.ts) and a real follower (partyFollower.ts) on a fake engine,
// talking through a fake Realtime server, all on one simulated clock.
import { expect } from "bun:test";
import type { AccountBackend, PartyHandlers, PartyPresence } from "../src/lib/account/backend";
import { parsePresence } from "../src/lib/party/messages";
import { createPartyRoom, memberStatus, type PartyClock, type PartyRoom, type PartyState } from "../src/lib/party/room";
import { createPartyFollower, FRAME_STEP_EVENT } from "../src/components/player/partyFollower";
import type { MediaLike } from "../src/components/player/mpvMedia";

// --- Clock -------------------------------------------------------------------

export class Sim implements PartyClock {
  t = 1000;
  private seq = 0;
  private q: { at: number; seq: number; fn: () => void; dead?: boolean }[] = [];
  now = () => this.t;
  wall = () => this.t;
  after(fn: () => void, ms: number) {
    const job = { at: this.t + ms, seq: ++this.seq, fn };
    this.q.push(job);
    return () => void (job.dead = true);
  }
  every(fn: () => void, ms: number) {
    let cancel = () => {};
    const run = () => {
      cancel = this.after(run, ms);
      fn();
    };
    cancel = this.after(run, ms);
    return () => cancel();
  }
  run(ms: number) {
    const until = this.t + ms;
    for (;;) {
      this.q = this.q.filter((j) => !j.dead);
      const next = this.q.reduce<(typeof this.q)[number] | null>((a, j) => (!a || j.at < a.at || (j.at === a.at && j.seq < a.seq) ? j : a), null);
      if (!next || next.at > until) break;
      this.q.splice(this.q.indexOf(next), 1);
      this.t = next.at;
      next.fn();
    }
    this.t = until;
  }
}

// --- Realtime server ---------------------------------------------------------

/** Broadcast with self-echo and presence, each client a fixed one-way latency away. */
export class Hub {
  private clients = new Map<string, { lag: number; handlers: PartyHandlers }>();
  private metas = new Map<string, Record<string, unknown>[]>();
  private ref = 0;
  /** Track calls from these members the server drops (a lost update). */
  dropTracks = new Set<string>();
  /** Broadcasts from these members the server drops. */
  dropMessages = new Set<string>();
  constructor(private sim: Sim) {}

  readonly party = {
    connect: (_code: string, me: PartyPresence, handlers: PartyHandlers) => {
      const id = me.id;
      const lag = this.lags.get(id) ?? 40;
      this.clients.set(id, { lag, handlers });
      this.sim.after(() => handlers.onStatus("joined"), lag * 2);
      return {
        send: (message: Record<string, unknown>) => this.sim.after(() => !this.dropMessages.has(id) && this.broadcast(message), lag),
        track: (p: PartyPresence) => this.sim.after(() => this.track(id, p), lag),
        reconnect: () => this.sim.after(() => handlers.onStatus("joined"), lag * 2),
        close: () =>
          this.sim.after(() => {
            this.clients.delete(id);
            this.lose(id);
          }, lag),
      };
    },
  };
  private lags = new Map<string, number>();
  setLag(id: string, ms: number) {
    this.lags.set(id, ms);
  }

  private track(id: string, p: PartyPresence) {
    if (!this.clients.has(id) || this.dropTracks.has(id)) return;
    this.metas.set(id, [{ ...p, presence_ref: String(++this.ref) }]);
    this.sync();
  }
  /** The server forgets a member that's still connected. */
  lose(id: string) {
    this.metas.delete(id);
    this.sync();
  }
  private sync() {
    const state = Object.fromEntries(this.metas);
    for (const { lag, handlers } of this.clients.values()) {
      const copy = JSON.parse(JSON.stringify(state)) as Record<string, unknown[]>;
      this.sim.after(() => handlers.onPresence(parsePresence(copy)), lag);
    }
  }
  private broadcast(message: Record<string, unknown>) {
    for (const { lag, handlers } of this.clients.values()) this.sim.after(() => handlers.onMessage({ ...message }), lag);
  }
}

// --- Engine ------------------------------------------------------------------

/**
 * A player engine. Like mpv, play/pause take effect (and `paused` changes)
 * only when the engine reports back, `engineLag` ms later; seeks load for
 * `seekMs`; and its clock runs `skew` times real time, so it drifts.
 */
export interface EngineOptions {
  skew?: number;
  engineLag?: number;
  seekMs?: number;
  cachedSeekMs?: number;
  gop?: number;
  download?: number;
}

export class FakeMedia extends EventTarget implements MediaLike {
  duration = 3600;
  ended = false;
  readyState = 4;
  buffered = { length: 1, start: () => 0, end: () => 3600 } as TimeRanges;
  volume = 1;
  muted = false;
  started = false;
  buffering = true;
  driving = false;
  private rate = 1;
  private playing = false;
  private pos = 0;
  private last: number;
  private generation = 0;
  private cachedAt = -Infinity;
  private available = 4;
  readonly videoId: string;
  readonly stats = { hardSeeks: 0, rateFlips: 0, echoes: 0, stalls: 0, cold: 0, cached: 0 };
  constructor(private sim: Sim, private o: EngineOptions = {}, videoId = MEDIA.videoId) {
    super();
    this.videoId = videoId;
    this.last = sim.t;
  }
  get healthy() { return (this.o.download ?? 1) >= 1; }
  get playbackRate() { return this.rate; }
  set playbackRate(rate: number) {
    this.settle();
    if (rate !== this.rate) this.stats.rateFlips++;
    this.rate = rate;
  }
  /** Tag engine events caused by a follower command, including asynchronous replies. */
  drive(fn: () => void) {
    this.driving = true;
    try { fn(); } finally { this.driving = false; }
  }
  private settle() {
    const elapsed = (this.sim.t - this.last) / 1000;
    this.last = this.sim.t;
    const played = this.playing && !this.buffering ? elapsed * this.rate * (this.o.skew ?? 1) : 0;
    this.pos += played;
    if (this.o.download && this.started && !this.buffering) {
      this.available = Math.min(8, this.available + elapsed * this.o.download - played);
      if (this.available <= 0) {
        this.stats.stalls++;
        this.available = 3;
        this.stall(3000 / this.o.download);
      }
    }
  }
  get paused() { return !this.playing; }
  get currentTime() {
    this.settle();
    return this.pos;
  }
  set currentTime(t: number) {
    this.settle();
    const driven = this.driving;
    const seq = ++this.generation;
    const cached = this.o.cachedSeekMs != null && Math.abs(t - this.cachedAt) <= 30;
    if (driven) {
      this.stats.hardSeeks++;
      if (cached) this.stats.cached++;
      else this.stats.cold++;
    }
    this.cachedAt = t;
    this.pos = t;
    this.ended = false;
    this.buffering = true;
    this.dispatchEvent(new Event("seeking"));
    this.sim.after(() => {
      if (this.generation !== seq) return;
      this.settle();
      if (this.o.gop) {
        this.pos = Math.floor(t / this.o.gop) * this.o.gop;
        // A second seeking notification arrives on the decoded keyframe.
        const snap = () => this.dispatchEvent(new Event("seeking"));
        if (driven) this.drive(snap);
        else snap();
      }
      this.buffering = false;
      this.available = 4;
      this.dispatchEvent(new Event("playing"));
    }, cached ? this.o.cachedSeekMs! : this.o.seekMs ?? 400);
  }
  report(playing: boolean) {
    this.settle();
    if (this.playing === playing) return;
    this.playing = playing;
    this.dispatchEvent(new Event(playing ? "play" : "pause"));
  }
  private change(playing: boolean) {
    const driven = this.driving;
    this.sim.after(() => driven ? this.drive(() => this.report(playing)) : this.report(playing), this.o.engineLag ?? 60);
  }
  play() {
    this.change(true);
    return Promise.resolve();
  }
  pause() { this.change(false); }
  stall(ms: number) {
    this.settle();
    const seq = ++this.generation;
    this.buffering = true;
    this.sim.after(() => {
      if (this.generation !== seq) return;
      this.settle();
      this.buffering = false;
    }, ms);
  }
  load(start: number, loadMs = 1500) {
    this.pos = start;
    this.last = this.sim.t;
    this.sim.after(() => {
      this.buffering = false;
      this.drive(() => this.report(true));
      this.started = true;
      this.dispatchEvent(new Event("started"));
    }, loadMs);
  }
}

// --- Members -----------------------------------------------------------------

export const MEDIA = { type: "series" as const, metaId: "tt0000155", videoId: "tt0000155:1:3", label: "S1:E3 · The Lighthouse Keeper" };

export interface Member {
  room: PartyRoom;
  media: FakeMedia | null;
  follower?: ReturnType<typeof createPartyFollower>;
  stop?: () => void;
  wallOffset: number;
  sleepUntil: number;
  now: () => number;
  sleep(ms: number): void;
  players: FakeMedia[];
}

/** What a member's room talks through: the plain fake server, or the fault-injecting one (partyChaos.ts). */
export interface SimServer {
  party: AccountBackend["party"];
  setLag(id: string, ms: number): void;
}

export function setup<H extends SimServer = Hub>(makeHub: (sim: Sim) => H = (sim) => new Hub(sim) as unknown as H) {
  const sim = new Sim();
  const hub = makeHub(sim);
  let n = 0;
  /** `freshIds`: each join after the first gets a new id, as the app's do (member-2, member-2-2, …). */
  const member = (lag?: number, { freshIds = false } = {}): Member => {
    const id = `member-${++n}`;
    let joins = 0;
    hub.setLag(id, lag ?? 30 + n * 25);
    let slept = 0, frozenUntil = 0;
    const client: Member = {
      room: null!, media: null, wallOffset: 0, sleepUntil: 0, players: [],
      now: () => Math.max(sim.now(), frozenUntil) - slept,
      sleep(ms) {
        this.sleepUntil = frozenUntil = sim.now() + ms;
        slept += ms;
        this.media?.stall(ms);
      },
    };
    const clock: PartyClock = {
      now: client.now, wall: () => sim.wall() + client.wallOffset,
      after(fn, ms) {
        let cancel: () => void;
        const run = () => {
          if (client.sleepUntil > sim.now()) cancel = sim.after(run, client.sleepUntil - sim.now());
          else fn();
        };
        cancel = sim.after(run, ms);
        return () => cancel();
      },
      every(fn, ms) {
        let cancel: () => void;
        const run = () => { cancel = clock.after(run, ms); fn(); };
        cancel = clock.after(run, ms);
        return () => cancel();
      },
    };
    const room = createPartyRoom({
      party: () => hub.party,
      clock,
      chime: () => {},
      formatTime: (s) => `${s}`,
      newId: () => {
        const next = freshIds && joins++ ? `${id}-${joins}` : id;
        hub.setLag(next, lag ?? 30 + n * 25);
        return next;
      },
      randomBytes: (k) => new Uint8Array(k).fill(7),
    });
    client.room = room;
    return client;
  };
  /** Open the player on the room's video: what Player.tsx and usePartySync do. */
  const watch = (m: Member, start: number, engine: ConstructorParameters<typeof FakeMedia>[1] = {}, loadMs?: number) => {
    const videoId = m.room.getParty()?.playback?.media.videoId ?? MEDIA.videoId;
    const media = new FakeMedia(sim, engine, videoId);
    m.players.push(media);
    let viewerSeek = false;
    m.media = media;
    const f = createPartyFollower({
      media,
      videoId,
      room: () => m.room.getParty()?.playback ?? null,
      act: (patch) => {
        if (patch.paused === undefined ? !viewerSeek : media.driving) media.stats.echoes++;
        if (patch.paused === undefined) viewerSeek = false;
        m.room.partyAct(patch);
      },
      expected: m.room.expectedPosition,
      now: m.now,
      started: () => media.started,
      buffering: () => media.buffering,
    });
    m.follower = { ...f, jump: () => media.drive(f.jump) };
    media.addEventListener("play", f.onPlayPause);
    media.addEventListener("pause", f.onPlayPause);
    media.addEventListener("seeking", () => { viewerSeek = !media.driving; f.onSeeking(); });
    media.addEventListener(FRAME_STEP_EVENT, f.onStep);
    media.addEventListener("started", () => {
      if (m.media !== media) return;
      m.room.setPartyWaiting(false);
      media.drive(f.tick);
    });
    let stalled = false, since = 0, lastReport = -Infinity;
    const stopTicks = sim.every(() => {
      if (sim.now() < m.sleepUntil) return;
      media.drive(f.tick);
      if (!engine.download || !media.started) return;
      if (!media.buffering) since = 0;
      else since ||= sim.now();
      const on = !!since && sim.now() - since >= 1000 && (stalled || !media.paused);
      if (stalled !== on || sim.now() - lastReport >= 5000) {
        lastReport = sim.now();
        m.room.reportPosition(videoId, media.currentTime, media.paused || on, on);
        m.room.setPartyBuffering(on);
        stalled = on;
      }
    }, 250);
    m.room.setPartyAway(false);
    m.stop = () => {
      f.stop();
      stopTicks();
      m.room.setPartyAway(true);
    };
    media.load(start, loadMs);
    return media;
  };
  return { sim, hub, member, watch };
}

/**
 * A stall of `ms` mid-video on `m`'s player, told to the room as usePartySync
 * tells it: after a second, that it stalled where it stopped; cleared when it plays.
 */
export function stall(sim: Sim, m: Member, ms: number, shownAfter = 1000) {
  const media = m.media!;
  media.stall(ms);
  let shown = false;
  const show = sim.after(() => {
    if (m.media !== media) return;
    shown = true;
    m.room.reportPosition(media.videoId, media.currentTime, true, true);
    m.room.setPartyBuffering(true);
  }, shownAfter);
  sim.after(() => {
    show();
    if (m.media !== media) return;
    if (shown) m.room.reportPosition(media.videoId, media.currentTime, media.paused, false);
    m.room.setPartyBuffering(false);
  }, ms);
}

/** Start a party on A, playing at `at`, and join B; both players up. */
export function partyOfTwo(engineB: ConstructorParameters<typeof FakeMedia>[1] = {}, { pauseFirst = false } = {}) {
  const s = setup();
  const a = s.member();
  const b = s.member();
  const ma = s.watch(a, 100);
  s.sim.run(2000);
  a.room.startParty(MEDIA, ma.currentTime, false, { name: "Ash", avatar: "" });
  s.sim.run(1000);
  if (pauseFirst) {
    ma.pause(); // the viewer pauses
    s.sim.run(2000);
  }
  const code = a.room.getParty()!.code;
  void b.room.joinParty(code, { name: "Bea", avatar: "" });
  s.sim.run(1000);
  expect(b.room.getParty()?.playback).toBeTruthy(); // the room's timeline arrived: joined
  return { ...s, a, b, ma, mb: s.watch(b, b.room.partyPosition(MEDIA.videoId)!, engineB) };
}

export const statusOf = (p: PartyState, id: string) => {
  const m = p.members.find((x) => x.id === id);
  return m ? memberStatus(m, p.playback) : "gone";
};

export interface WatchMetrics {
  samples: number;
  echoes: number;
  seeksPerMin: number;
  healthySeeksPerMin: number;
  flipsPerMin: number;
  freezePct: number;
  driftP95: number;
  roomP95: number;
  connectedP95: number;
  longestFreeze: number;
  deadlocks: number;
}

/** Sample continuously, including seek recovery, stalls, holds, and network faults.
 * Local drift measures the follower. Room drift includes edits still in transit.
 * Resource-starved players still count toward deadlocks, seek, echo and rate budgets.
 */
export function measureParty(sim: Sim, members: Member[], connected: (id: string) => boolean = () => true) {
  const started = sim.now();
  const totals = (m: Member) => m.players.reduce((sum, { stats, healthy }) => ({
    healthySeeks: sum.healthySeeks + (healthy ? stats.hardSeeks : 0),
    seeks: sum.seeks + stats.hardSeeks, flips: sum.flips + stats.rateFlips, echoes: sum.echoes + stats.echoes,
  }), { healthySeeks: 0, seeks: 0, flips: 0, echoes: 0 });
  const before = members.map(totals);
  const local: number[] = [], room: number[] = [], online: number[] = [];
  let frozen = 0, longestFreeze = 0;
  const still = new Map<Member, number>(), last = new Map<Member, number>(), deadlocks = new Set<Member>();
  const cancel = sim.every(() => {
    const host = members.find((m) => {
      const s = m.room.getParty();
      return s && s.hostId === s.me;
    });
    for (const m of members) {
      const state = m.room.getParty(), p = state?.playback, media = m.media;
      if (!m.stop || !media?.started || !p || state?.knocking || sim.now() < m.sleepUntil) {
        still.delete(m);
        continue;
      }
      const pos = media.currentTime;
      const prev = last.get(m);
      last.set(m, pos);
      if (!p.paused && (p.held || media.paused || media.buffering || pos === prev)) {
        const elapsed = (still.get(m) ?? 0) + 250;
        still.set(m, elapsed);
        if (elapsed > 35_000) deadlocks.add(m);
        if (media.healthy) {
          frozen++;
          longestFreeze = Math.max(longestFreeze, elapsed);
        }
      } else still.delete(m);
      if (!media.healthy) continue;
      local.push(Math.abs(m.room.expectedPosition(p) - pos));
      const target = host?.room.partyPosition(media.videoId);
      if (target != null) {
        const drift = Math.abs(target - pos);
        room.push(drift);
        if (connected(state.me) && connected(host!.room.getParty()!.me)) online.push(drift);
      }
    }
  }, 250);
  return (): WatchMetrics => {
    cancel();
    const minutes = (sim.now() - started) / 60_000;
    const counts = members.map(totals);
    const p95 = (values: number[]) => values.sort((a, b) => a - b)[Math.ceil(values.length * 0.95) - 1] ?? Infinity;
    return {
      samples: local.length,
      echoes: counts.reduce((sum, c, i) => sum + c.echoes - (before[i]?.echoes ?? 0), 0),
      seeksPerMin: Math.max(...counts.map((c, i) => (c.seeks - (before[i]?.seeks ?? 0)) / minutes)),
      healthySeeksPerMin: Math.max(...counts.map((c, i) => (c.healthySeeks - (before[i]?.healthySeeks ?? 0)) / minutes)),
      flipsPerMin: Math.max(...counts.map((c, i) => (c.flips - (before[i]?.flips ?? 0)) / minutes)),
      freezePct: 100 * frozen / Math.max(1, local.length),
      driftP95: p95(local), connectedP95: p95(online), roomP95: p95(room), longestFreeze: longestFreeze / 1000, deadlocks: deadlocks.size,
    };
  };
}

export function printMetrics(name: string, runs: WatchMetrics[]) {
  if (process.env.PARTY_STATS) {
    for (const key of ["seeksPerMin", "healthySeeksPerMin", "flipsPerMin", "freezePct", "longestFreeze", "connectedP95", "driftP95"] as const) {
      const sorted = runs.map((r, i) => ({ seed: i + 1, n: r[key] })).sort((a,b) => b.n - a.n);
      console.log(key, sorted.slice(0, 5).map((s) => s.seed + "=" + s.n.toFixed(2)).join(" "), "p95", sorted[Math.floor(runs.length * 0.05)].n.toFixed(2));
    }
  }
  const max = (k: keyof WatchMetrics) => Math.max(...runs.map((r) => r[k])).toFixed(2);
  const sum = (k: keyof WatchMetrics) => runs.reduce((n, r) => n + r[k], 0);
  console.log(`${name} (${runs.length} ${runs.length === 1 ? "run" : "runs"}, ${sum("samples")} samples): ${sum("echoes")} echoes, ${sum("deadlocks")} deadlocks; worst run: ` +
    `${max("seeksPerMin")} seeks/min, ${max("healthySeeksPerMin")} healthy seeks/min, ${max("flipsPerMin")} rate flips/min, ${max("freezePct")}% frozen, ${max("longestFreeze")}s longest freeze, ` +
    `${max("driftP95")}s local p95, ${max("connectedP95")}s connected p95, ${max("roomP95")}s room p95 incl. outages`);
}
