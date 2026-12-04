import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { MpvMedia } from "../../src/components/player/mpvMedia";

const property = (name: string, data: unknown, held?: boolean) => emit("mpv://property", { name, data, ...(held ? { held } : {}) });
const tick = () => new Promise((r) => setTimeout(r, 0));

async function mountMpv(paused = true) {
  const m = new MpvMedia();
  await m.attach();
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
    let count = 0;
    m.addEventListener("ended", () => count++);
    await property("eof-reached", true);
    expect(m.ended).toBe(true);
    expect(count).toBe(1);
  });

  test("seeking back or mpv clearing clears ended; seeking to the end keeps it", async () => {
    for (const [act, want] of [
      [(m: MpvMedia) => void (m.currentTime = 300), false],
      [(m: MpvMedia) => property("eof-reached", false), false],
      [(m: MpvMedia) => void (m.currentTime = 600), true],
    ] as const) {
      const m = await mountMpv();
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
});
