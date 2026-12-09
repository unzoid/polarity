import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { MpvMedia } from "../../src/components/player/mpvMedia";

const property = (name: string, data: unknown, held?: boolean, extra?: { owner?: number; load?: number }) =>
  emit("mpv://property", { name, data, ...(held ? { held } : {}), ...extra });
const mpvEvent = (event: string, extra?: { reason?: string; file_error?: string; owner?: number; load?: number }) =>
  emit("mpv://event", { event, ...extra });
const tick = () => new Promise((r) => setTimeout(r, 0));

async function mountMpv(paused = true) {
  const m = new MpvMedia();
  await m.attach();
  m.load("http://127.0.0.1:1/test.mkv");
  await tick();
  await tick();
  await mpvEvent("file-loaded");
  await mpvEvent("playback-restart");
  await property("duration", 600);
  await property("time-pos", 100);
  await property("pause", paused);
  return m;
}

describe("mpv's ended state", () => {
  beforeEach(() => mockIPC(() => undefined, { shouldMockEvents: true }));
  afterEach(() => clearMocks());

  test("reaching the end is reported once", async () => {
    const m = await mountMpv();
    await property("time-pos", 595);
    let count = 0;
    m.addEventListener("ended", () => count++);
    await property("eof-reached", true);
    expect(m.ended).toBe(true);
    expect(count).toBe(1);
  });

  test("premature eof-reached mid-video emits recoverable prematureEof error instead of ended", async () => {
    const m = await mountMpv();
    let ended = 0;
    let errors = 0;
    m.addEventListener("ended", () => ended++);
    m.addEventListener("error", () => errors++);
    await property("eof-reached", true); // time-pos is 100 / 600
    expect(m.ended).toBe(false);
    expect(ended).toBe(0);
    expect(errors).toBe(1);
    expect(m.error?.prematureEof).toBe(true);
  });

  test("seeking back or mpv clearing clears ended; seeking to the end keeps it", async () => {
    for (const [act, want] of [
      [(m: MpvMedia) => void (m.currentTime = 300), false],
      [(m: MpvMedia) => property("eof-reached", false), false],
      [(m: MpvMedia) => void (m.currentTime = 600), true],
    ] as const) {
      const m = await mountMpv();
      await property("time-pos", 595);
      await property("eof-reached", true);
      await act(m);
      expect(m.ended).toBe(want);
    }
  });
});

describe("seeking in mpv", () => {
  const commands: unknown[][] = [];
  beforeEach(() => {
    commands.length = 0;
    mockIPC((cmd, args) => {
      if (cmd === "mpv_command") commands.push((args as { args: unknown[] }).args);
    }, { shouldMockEvents: true });
  });
  afterEach(() => clearMocks());

  test("every seek is exact, rapid back-and-forth keeps playhead, and position follows mpv once landed", async () => {
    const m = await mountMpv();
    m.currentTime = 110;
    expect(commands.at(-1)).toEqual(["seek", 110, "absolute+exact"]);

    commands.length = 0;
    m.currentTime = 100;
    commands.length = 0;
    m.currentTime = m.currentTime + 10;
    m.currentTime = m.currentTime - 10;
    expect(commands.map((c) => c[1])).toEqual([110, 100]);
    await property("seeking", true);
    await property("time-pos", 110);
    await property("seeking", false);
    expect(m.currentTime).toBe(100);
    m.currentTime = m.currentTime - 10;
    expect(commands.at(-1)).toEqual(["seek", 90, "absolute+exact"]);

    const m2 = await mountMpv();
    m2.currentTime = 150;
    await property("time-pos", 100);
    expect(m2.currentTime).toBe(150);
    await property("time-pos", 150.04);
    await property("time-pos", 151);
    expect(m2.currentTime).toBe(151);
  });

  test("seekFast uses keyframe seeking, holds playhead while seeking, and emits seeked on landing", async () => {
    const m = await mountMpv(false);
    const events: string[] = [];
    for (const ev of ["seeking", "seeked", "waiting", "playing"]) m.addEventListener(ev, () => events.push(ev));

    commands.length = 0;
    m.seekFast(420);
    expect(commands.at(-1)).toEqual(["seek", 420, "absolute+keyframes"]);
    expect(events).toEqual(["seeking"]);
    expect(m.currentTime).toBe(420);
    await tick(); // seek IPC acked

    // Stale pre-seek time-pos is ignored while seeking.
    await property("seeking", true);
    await property("time-pos", 101);
    expect(m.currentTime).toBe(420);

    // Keyframe seek finishes slightly before 420s -> emits seeked and accepts real landed keyframe time.
    await property("seeking", false);
    expect(events).toContain("seeked");
    await property("time-pos", 418.2);
    expect(m.currentTime).toBeGreaterThanOrEqual(418.2);
    expect(m.currentTime).toBeLessThan(420);
  });

  test("fast seeking=true -> seeking=false arriving before mpv_command resolves clears buffering instead of sticking", async () => {
    let resolveSeek: (() => void) | null = null;
    mockIPC((cmd, args) => {
      if (cmd === "mpv_command") {
        const a = (args as { args: unknown[] }).args;
        commands.push(a);
        if (a[0] === "seek") return new Promise<void>((r) => { resolveSeek = r; });
      }
    }, { shouldMockEvents: true });

    const m = await mountMpv(false);
    const events: string[] = [];
    for (const ev of ["seeking", "seeked", "waiting", "playing"]) m.addEventListener(ev, () => events.push(ev));

    // Click Skip Intro: seek IPC is still awaiting invoke() reply when mpv emits seeking=true then seeking=false.
    m.currentTime = 195;
    expect(events).toEqual(["seeking"]);

    await property("seeking", true);
    expect(events).toEqual(["seeking", "waiting"]);

    await property("seeking", false);
    expect(events).toEqual(["seeking", "waiting", "seeked", "playing"]);

    resolveSeek?.();
    await tick();
  });

  test("superseded seeking=false before seeking=true is still ignored while a newer seek IPC is in flight", async () => {
    const seekResolvers: (() => void)[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "mpv_command") {
        const a = (args as { args: unknown[] }).args;
        commands.push(a);
        if (a[0] === "seek") return new Promise<void>((r) => { seekResolvers.push(r); });
      }
    }, { shouldMockEvents: true });

    const m = await mountMpv(false);
    const events: string[] = [];
    for (const ev of ["seeked", "waiting", "playing"]) m.addEventListener(ev, () => events.push(ev));

    m.currentTime = 200;
    await property("seeking", true);
    // User issues a newer seek before the first seek finishes.
    m.currentTime = 260;
    events.length = 0;

    // Stale seeking=false from the first seek arrives before the second seek starts or is acked.
    await property("seeking", false);
    expect(events).not.toContain("seeked");
    expect(events).not.toContain("playing");

    // Second seek starts and finishes -> emits seeked and playing cleanly.
    await property("seeking", true);
    await property("seeking", false);
    expect(events).toContain("seeked");
    expect(events).toContain("playing");

    seekResolvers.forEach((r) => r());
    await tick();
  });

  test("unseekable stream that ignores seek unfreezes playhead after SEEK_STALE_MS", async () => {
    const origNow = performance.now.bind(performance);
    let now = 10_000;
    performance.now = () => now;
    try {
      const m = await mountMpv(false);
      m.currentTime = 250;
      await tick();

      // Stream ignores seek (no seeking=true/false) and keeps reporting pre-seek time-pos.
      now += 500;
      await property("time-pos", 100.5);
      expect(m.currentTime).toBe(250);

      // Past SEEK_STALE_MS (3500 ms), playhead stops holding the unreachable target and follows real time-pos.
      now += 3500;
      await property("time-pos", 104.0);
      expect(m.currentTime).toBe(104.0);
    } finally {
      performance.now = origNow;
    }
  });

  test("rejected seek command recovers playing/canplay instead of leaving waitingVisual stuck", async () => {
    let rejectSeek: ((err: Error) => void) | null = null;
    mockIPC((cmd, args) => {
      if (cmd === "mpv_command") {
        const a = (args as { args: unknown[] }).args;
        if (a[0] === "seek") return new Promise<void>((_, rej) => { rejectSeek = rej; });
      }
    }, { shouldMockEvents: true });

    const m = await mountMpv(false);
    const events: string[] = [];
    for (const ev of ["waiting", "playing", "canplay"]) m.addEventListener(ev, () => events.push(ev));

    // Put media into waiting state via prior buffering that cleared before a failed seek, or waiting during seek.
    await property("paused-for-cache", true);
    await property("paused-for-cache", false);
    events.length = 0;

    // Simulate a waiting state from seeking=true -> seeking=false dropped by supersede, then command rejects.
    m.currentTime = 240;
    await property("seeking", true);
    await property("seeking", false); // finishes seeking cleanly
    // Now start another seek where waiting is active and mpv rejects it without emitting seeking=true.
    await property("paused-for-cache", true);
    m.currentTime = 300;
    await property("paused-for-cache", false);
    // Still waitingVisual because seek is pending? No, paused-for-cache=false already emitted playing since !mpvSeeking.
    // Test the direct case: rejected seek while waitingVisual is true (e.g. seek failed right after waiting).
    events.length = 0;
    await property("seeking", true);
    // Suppose mpv cleared seeking on its own (stale superseded) and then the seek IPC rejects.
    m.currentTime = 320;
    await property("seeking", false); // ignored as stale superseded while seekPending & !seekStarted & !seekAcked -> mpvSeeking is now false, waitingVisual is still true!
    expect(events).toEqual(["waiting"]);

    rejectSeek?.(new Error("mpv didn't respond"));
    await tick();
    await tick();
    expect(events).toContain("playing");
  });

  test("missed seeking=false and missed paused-for-cache=false self-heal when time-pos steadily advances", async () => {
    const origNow = performance.now.bind(performance);
    let now = 20_000;
    performance.now = () => now;
    try {
      const m = await mountMpv(false);
      const events: string[] = [];
      for (const ev of ["waiting", "seeked", "playing"]) m.addEventListener(ev, () => events.push(ev));

      // 1. Stuck seeking=true (missed seeking=false): steady playback past SEEK_STALE_MS recovers.
      m.currentTime = 200;
      await tick();
      await property("seeking", true);
      events.length = 0;

      // Pre-threshold ticks must NOT prematurely clear seeking.
      now += 1000;
      await property("time-pos", 200.25);
      await property("time-pos", 200.5);
      expect(events).toEqual([]);

      // Past SEEK_STALE_MS: 2 steady forward ticks totaling >= 0.3s self-heal seeked + playing.
      now += 3000;
      await property("time-pos", 200.75);
      await property("time-pos", 201.0);
      expect(events).toEqual(["seeked", "playing"]);

      // 2. Stuck paused-for-cache=true (missed paused-for-cache=false): steady playback past 1s recovers.
      await property("paused-for-cache", true);
      expect(m.isBuffering).toBe(true);
      events.length = 0;

      // Stationary time-pos does not heal genuine buffering.
      now += 2000;
      await property("time-pos", 201.0);
      await property("time-pos", 201.0);
      expect(m.isBuffering).toBe(true);
      expect(events).toEqual([]);

      // 3 steady forward ticks totaling >= 0.5s heal stuck buffering flag and emit playing.
      await property("time-pos", 201.25);
      await property("time-pos", 201.5);
      await property("time-pos", 201.75);
      expect(m.isBuffering).toBe(false);
      expect(events).toEqual(["playing"]);
    } finally {
      performance.now = origNow;
    }
  });
});

describe("autocrop holding playback for a screenshot (#424)", () => {
  beforeEach(() => mockIPC(() => {}, { shouldMockEvents: true }));
  afterEach(() => clearMocks());

  async function playing() {
    const m = await mountMpv(false);
    const events: string[] = [];
    for (const type of ["play", "pause", "playing", "waiting"]) m.addEventListener(type, () => events.push(type));
    const notes: string[] = [];
    m.addEventListener("watch", (e) => notes.push((e as CustomEvent<string>).detail));
    return { m, events, notes };
  }

  test("held pause is not a viewer pause, stands clock still, and follows mpv after", async () => {
    const { m, events, notes } = await playing();
    await property("pause", true, true);
    expect(m.paused).toBe(false);
    const at = m.currentTime;
    await new Promise((r) => setTimeout(r, 30));
    expect(m.currentTime).toBe(at);
    await property("pause", false, true);
    expect(m.paused).toBe(false);
    expect(events).toEqual([]);
    expect(notes.some((n) => /held/.test(n))).toBe(true);
    await property("time-pos", 100.5);
    expect(m.currentTime).toBeGreaterThanOrEqual(100.5);
  });

  test("viewer's own pause counts, resuming from it fires play even if held, and watch lines arrive", async () => {
    const { m, events, notes } = await playing();
    await property("pause", true);
    expect(m.paused).toBe(true);
    expect(events).toContain("pause");
    await property("pause", false, true);
    expect(m.paused).toBe(false);
    expect(events).toContain("play");
    await emit("mpv://watch", { text: "autocrop: bars 140/0 px from 12.000 s, keyframe" });
    expect(notes).toContain("autocrop: bars 140/0 px from 12.000 s, keyframe");
  });
});

describe("which player an mpv call is for", () => {
  const urlA = "https://media.example.com/a.mkv";
  const urlB = "https://media.example.com/b.mkv";
  const calls: [string, Record<string, unknown>][] = [];
  const resolvers: (() => void)[] = [];
  const seen = (cmd: string) => calls.filter(([c]) => c === cmd);
  const until = async (cmd: string, n = 1) => {
    for (let i = 0; i < 50 && seen(cmd).length < n; i++) await tick();
  };

  beforeEach(() => {
    calls.length = 0;
    resolvers.length = 0;
    mockIPC((cmd, args) => {
      calls.push([cmd, (args ?? {}) as Record<string, unknown>]);
      if (cmd === "mpv_load") return new Promise<void>((r) => resolvers.push(r));
    }, { shouldMockEvents: true });
  });
  afterEach(() => clearMocks());

  test("calls name their player and two players have different numbers", async () => {
    const a = new MpvMedia();
    const b = new MpvMedia();
    await a.attach();
    await b.attach();
    a.load(urlA);
    b.load(urlB);
    await until("mpv_load", 2);
    const [first, second] = seen("mpv_load");
    expect(typeof first[1].owner).toBe("number");
    expect(first[1].owner).not.toBe(second[1].owner);
    a.stop();
    resolvers[0]();
    await tick();
    await tick();
    await until("mpv_stop");
    expect(seen("mpv_stop")[0][1].owner).toBe(first[1].owner);
  });

  test("a load answered after a stop reports nothing; one not stopped reports playing", async () => {
    for (const stopFirst of [true, false]) {
      const a = new MpvMedia();
      await a.attach();
      let played = 0;
      a.addEventListener("play", () => played++);
      a.load(urlA);
      await until("mpv_load", resolvers.length + 1);
      if (stopFirst) a.stop();
      resolvers.at(-1)!();
      await tick();
      await tick();
      expect(played).toBe(stopFirst ? 0 : 1);
    }
  });

  test("CRITICAL-3/4 & PERF-4: owner scoping, no premature playing, file-loaded fallback, initialProps, startPaused, loopback skip", async () => {
    const a = new MpvMedia();
    await a.attach();
    const events: string[] = [];
    for (const t of ["loadedmetadata", "canplay", "play", "pause", "playing", "waiting", "ended", "error"]) {
      a.addEventListener(t, () => events.push(t));
    }

    // Before load() (not running): all property & event traffic must be ignored.
    await property("duration", 1400);
    await property("pause", false);
    await property("eof-reached", true);
    await mpvEvent("end-file", { reason: "error", file_error: "stale" });
    expect(events).toEqual([]);
    expect(a.ended).toBe(false);

    // Queue early props including pause=true before load(): flushed into mpv_load initialProps & startPaused (0 mpv_set IPCs).
    void a.set("volume", 80);
    void a.set("sub-pos", 92);
    void a.set("pause", true);
    const localUrl = "http://127.0.0.1:4242/stream.mkv";
    a.load(localUrl);
    await until("mpv_load", 1);
    const [, loadArgs] = seen("mpv_load")[0];
    const ownerA = loadArgs.owner as number;
    expect(loadArgs.initialProps).toEqual({ volume: 80, "sub-pos": 92 });
    expect(loadArgs.startPaused).toBe(true);
    expect(seen("mpv_set")).toHaveLength(0);
    // Loopback URLs skip stream probe listener IPC.
    expect(calls.some(([c]) => c === "plugin:event|listen" && JSON.stringify(calls).includes("probe"))).toBe(false);

    resolvers[0]();
    await tick();
    await tick();
    expect(events).toEqual(["pause"]);
    events.length = 0;

    // Events from another owner are dropped completely.
    await property("pause", false, false, { owner: ownerA + 999 });
    await property("eof-reached", true, false, { owner: ownerA + 999 });
    await mpvEvent("file-loaded", { owner: ownerA + 999 });
    await mpvEvent("playback-restart", { owner: ownerA + 999 });
    expect(events).toEqual([]);

    // Premature pause:false / paused-for-cache:false / seeking:false before file-loaded + playback-restart MUST NOT emit "playing".
    await property("pause", false, false, { owner: ownerA });
    await property("paused-for-cache", false, false, { owner: ownerA });
    await property("seeking", false, false, { owner: ownerA });
    expect(events).not.toContain("playing");

    // file-loaded without duration still fires loadedmetadata + canplay so missing-duration streams never wedge.
    await mpvEvent("file-loaded", { owner: ownerA });
    expect(events).toContain("loadedmetadata");
    expect(events).toContain("canplay");
    expect(events).not.toContain("playing");

    // playback-restart triggers "playing" once unpaused and not buffering.
    await mpvEvent("playback-restart", { owner: ownerA });
    expect(events).toContain("playing");

    // mpv_set and mpv_command include owner.
    await a.set("speed", 1.25);
    await a.command("get_property", "time-pos");
    expect(seen("mpv_set").at(-1)?.[1].owner).toBe(ownerA);
    expect(seen("mpv_command").at(-1)?.[1].owner).toBe(ownerA);

    // After stop(), running is false immediately and trailing events are ignored.
    events.length = 0;
    a.stop();
    await property("eof-reached", true, false, { owner: ownerA });
    await mpvEvent("end-file", { reason: "error", file_error: "late", owner: ownerA });
    expect(events).toEqual([]);
  });

  test("load resets stale buffering across loads, sends monotonic turns, and duplicate stop skips redundant IPC", async () => {
    const a = new MpvMedia();
    await a.attach();
    const events: string[] = [];
    for (const t of ["waiting", "playing", "canplay"]) a.addEventListener(t, () => events.push(t));

    // Load #1 enters buffering under load=1.
    a.load(urlA);
    await until("mpv_load", 1);
    const load1Args = seen("mpv_load")[0][1];
    const owner = load1Args.owner as number;
    const turn1 = load1Args.turn as number;
    expect(typeof turn1).toBe("number");
    resolvers[0]();
    await tick();
    await tick();

    await mpvEvent("file-loaded", { owner, load: 1 });
    await mpvEvent("playback-restart", { owner, load: 1 });
    await property("pause", false, false, { owner, load: 1 });
    await property("paused-for-cache", true, false, { owner, load: 1 });
    expect(a.isBuffering).toBe(true);

    // Stop twice -> only ONE mpv_stop IPC is emitted with turn > turn1.
    a.stop();
    a.stop();
    await until("mpv_stop", 1);
    expect(seen("mpv_stop")).toHaveLength(1);
    const stopTurn = seen("mpv_stop")[0][1].turn as number;
    expect(stopTurn).toBeGreaterThan(turn1);
    expect(a.isBuffering).toBe(false);

    // Load #2 starts cleanly with turn > stopTurn; stale paused-for-cache=false from load=1 is ignored
    // without stranding buffering=true, so load=2 emits playing as soon as playback-restart arrives.
    events.length = 0;
    a.load(urlB);
    await until("mpv_load", 2);
    const turn2 = seen("mpv_load")[1][1].turn as number;
    expect(turn2).toBeGreaterThan(stopTurn);
    resolvers[1]();
    await tick();
    await tick();

    await property("paused-for-cache", true, false, { owner, load: 1 }); // stale load=1 dropped
    expect(a.isBuffering).toBe(false);

    await mpvEvent("file-loaded", { owner, load: 2 });
    await mpvEvent("playback-restart", { owner, load: 2 });
    await property("pause", false, false, { owner, load: 2 });
    expect(events).toContain("playing");
  });
});
