import { describe, expect, test } from "bun:test";
import { jsonRes } from "./helpers/stubs";
import {
  BUSY_AFTER, concurrency, ExclusivePriorityQueue, Limiter, limitedFetch,
  LoadCoordinator, PRIORITY, retryAfter, TIER, type Clock, type HostLimits,
} from "../src/lib/net/limiter";

function fakeClock(): Clock & { t: number; slept: number[] } {
  const c = {
    t: 0,
    slept: [] as number[],
    now: () => c.t,
    sleep: async (ms: number, signal?: AbortSignal) => {
      if (signal?.aborted) throw signal.reason;
      c.slept.push(ms);
      c.t += ms;
    },
  };
  return c;
}

const limits: HostLimits = { burst: 3, perMinute: 60, retries: 1, defaultWait: 10_000, maxWait: 30_000 };
const mk = (patch: Partial<HostLimits> = {}) => {
  const clock = fakeClock();
  return { clock, l: new Limiter({ ...limits, ...patch }, clock) };
};

describe("Limiter", () => {
  test("lets the burst go at once, then one a second at 60 a minute", async () => {
    const { clock, l } = mk();
    const times: number[] = [];
    for (let i = 0; i < 5; i++) { await l.take(); times.push(clock.t); }
    expect(times).toEqual([0, 0, 0, 1000, 2000]);
  });

  test("a pause holds everyone, and the burst starts empty after it", async () => {
    const { clock, l } = mk();
    l.pause(5000);
    await l.take();
    expect(clock.t).toBe(6000);
  });

  test("the host's own limit keeps any minute under it", async () => {
    const { clock, l } = mk({ burst: 10 });
    l.setLimit(30);
    let n = 0;
    while (clock.t < 60_000) { await l.take(); if (clock.t < 60_000) n++; }
    expect(n).toBeLessThanOrEqual(30);
  });

  test("an aborted wait stops", async () => {
    const { l } = mk();
    const ac = new AbortController();
    ac.abort(new Error("gone"));
    await expect(l.take(ac.signal)).rejects.toThrow("gone");
  });
});

describe("retryAfter", () => {
  const now = Date.parse("2026-11-05T12:00:00Z");
  test.each([
    ["7", 0, 7000],
    [null, 0, null],
    ["soon", 0, null],
    ["Thu, 05 Nov 2026 12:00:20 GMT", now, 20_000],
    ["Thu, 05 Nov 2026 11:00:00 GMT", now, 0],
  ] as [string | null, number, number | null][])("parses %p", (raw, t, expected) => {
    expect(retryAfter(raw, t)).toBe(expected);
  });
});

describe("limitedFetch", () => {
  test("waits out a 429's Retry-After once, then answers", async () => {
    const { clock, l } = mk();
    const replies = [jsonRes({}, 429, { "Retry-After": "4" }), jsonRes({}, 200)];
    const res = await limitedFetch(l, "https://api.example.com/x", {}, { clock, fetch: (async () => replies.shift()!) as unknown as typeof fetch });
    expect(res.status).toBe(200);
    expect(clock.t).toBeGreaterThanOrEqual(4000);
  });

  test("gives the 429 back after the retries, and caps the wait", async () => {
    const { clock, l } = mk();
    let calls = 0;
    const res = await limitedFetch(l, "https://api.example.com/x", {}, {
      clock,
      fetch: (async () => (calls++, jsonRes({}, 429, { "Retry-After": "3600" }))) as unknown as typeof fetch,
    });
    expect(res.status).toBe(429);
    expect(calls).toBe(2);
    expect(clock.t).toBeLessThanOrEqual(31_000);
  });

  test("reads the host's limit from its answers", async () => {
    const { clock, l } = mk({ burst: 1 });
    const f = (async () => jsonRes({}, 200, { "X-RateLimit-Limit": "121" })) as unknown as typeof fetch;
    await limitedFetch(l, "https://api.example.com/x", {}, { clock, fetch: f });
    await limitedFetch(l, "https://api.example.com/x", {}, { clock, fetch: f });
    expect(clock.t).toBe(500);
  });
});

describe("concurrency", () => {
  test("runs at most `limit` at once, in order, and passes results and errors through", async () => {
    const run = concurrency(2);
    let now = 0, peak = 0;
    const started: number[] = [];
    const results = await Promise.allSettled([0, 1, 2, 3, 4].map((i) => run(async () => {
      started.push(i);
      peak = Math.max(peak, ++now);
      await new Promise((r) => setTimeout(r, 5));
      now--;
      if (i === 3) throw new Error("three");
      return i * 10;
    })));
    expect(peak).toBe(2);
    expect(started).toEqual([0, 1, 2, 3, 4]);
    expect(results.map((r) => (r.status === "fulfilled" ? r.value : "err"))).toEqual([0, 10, 20, "err", 40]);
  });
});

describe("Limiter priorities (#109)", () => {
  test("once the burst is spent, the most urgent waiter goes next, whatever its arrival", async () => {
    const { l } = mk({ burst: 1 });
    await l.take();
    const order: string[] = [];
    const go = (name: string, p: number) => l.take(undefined, p).then(() => order.push(name));
    await Promise.all([go("background", PRIORITY.background), go("near", PRIORITY.near), go("page", PRIORITY.page), go("visible", PRIORITY.visible)]);
    expect(order).toEqual(["page", "visible", "near", "background"]);
  });

  test("a waiter's priority is read when its turn comes, so a row scrolled into view moves up", async () => {
    const { l } = mk({ burst: 1 });
    await l.take();
    let row: number = PRIORITY.background;
    const order: string[] = [];
    const a = l.take(undefined, PRIORITY.near).then(() => order.push("other"));
    const b = l.take(undefined, () => row).then(() => order.push("row"));
    row = PRIORITY.visible;
    await Promise.all([a, b]);
    expect(order).toEqual(["row", "other"]);
  });

  test("while the host is degraded, background work waits until nothing else has asked for a while", async () => {
    const { clock, l } = mk({ burst: 2, perMinute: 60 });
    l.setLimit(30);
    expect(l.reduced).toBe(true);
    await l.take();
    await l.take();
    const order: string[] = [];
    await Promise.all([
      l.take(undefined, PRIORITY.background).then(() => order.push(`background@${clock.t}`)),
      l.take(undefined, PRIORITY.visible).then(() => order.push(`visible@${clock.t}`)),
    ]);
    expect(order[0].startsWith("visible@")).toBe(true);
    expect(Number(order[1].split("@")[1])).toBeGreaterThanOrEqual(6000);
    l.setLimit(90);
    expect(l.reduced).toBe(false);
  });

  test("says it's busy while paused, and quiet once nobody waits", async () => {
    const { l } = mk();
    const seen: boolean[] = [];
    const stop = l.subscribe(() => seen.push(l.busy));
    l.pause(5000);
    expect(l.busy).toBe(true);
    await l.take();
    expect(l.busy).toBe(false);
    expect(seen).toEqual([true, false]);
    stop();
  });

  test("says it's busy once an on-screen request has waited a few seconds", async () => {
    const { clock, l } = mk({ burst: 1, perMinute: 6 });
    await l.take();
    let busyAt: number | undefined;
    l.subscribe(() => { if (l.busy && busyAt === undefined) busyAt = clock.t; });
    await l.take(undefined, PRIORITY.visible);
    expect(busyAt).toBe(BUSY_AFTER);
    expect(l.busy).toBe(false);
  });

  test("an aborted waiter leaves the queue and the next one goes", async () => {
    const { clock, l } = mk({ burst: 1 });
    await l.take();
    const ac = new AbortController();
    const gone = l.take(ac.signal, PRIORITY.page);
    ac.abort(new Error("gone"));
    await expect(gone).rejects.toThrow("gone");
    await l.take(undefined, PRIORITY.background);
    expect(clock.t).toBe(1000);
  });
});

describe("LoadCoordinator 4-tier shedding & ExclusivePriorityQueue", () => {
  test("sheds bestEffort and bulk during critical playback or >40% slow SLO, never critical", () => {
    const coord = new LoadCoordinator();
    expect(coord.shouldShed(TIER.bestEffort)).toBe(false);
    expect(coord.shouldShed(TIER.bulk)).toBe(false);
    const release = coord.enterCritical();
    expect([TIER.critical, TIER.degraded, TIER.bestEffort, TIER.bulk].map((t) => coord.shouldShed(t))).toEqual([false, false, true, true]);
    release();
    expect(coord.shouldShed(TIER.bestEffort)).toBe(false);
    for (let i = 0; i < 6; i++) coord.recordLatency(2500);
    for (let i = 0; i < 4; i++) coord.recordLatency(300);
    expect(coord.degraded).toBe(true);
    expect(coord.shouldShed(TIER.bestEffort)).toBe(true);
    expect(coord.shouldShed(TIER.critical)).toBe(false);
  });

  test("ExclusivePriorityQueue enforces 1 active task per key without head-of-line blocking other keys", async () => {
    const q = new ExclusivePriorityQueue<string>(2);
    const order: string[] = [];
    let releaseA1!: () => void, releaseB1!: () => void;
    const pA1 = q.run("host-a", async () => { order.push("start:A1"); await new Promise<void>((r) => (releaseA1 = r)); order.push("end:A1"); }, 0);
    const pA2 = q.run("host-a", async () => void order.push("start:A2"), 0);
    const pB1 = q.run("host-b", async () => { order.push("start:B1"); await new Promise<void>((r) => (releaseB1 = r)); order.push("end:B1"); }, 5);
    await Promise.resolve();
    expect(order).toEqual(["start:A1", "start:B1"]);
    expect(q.activeCount).toBe(2);
    expect(q.pendingCount).toBe(1);
    releaseB1();
    await pB1;
    expect(order).toEqual(["start:A1", "start:B1", "end:B1"]);
    releaseA1();
    await Promise.all([pA1, pA2]);
    expect(order).toEqual(["start:A1", "start:B1", "end:B1", "end:A1", "start:A2"]);
  });
});
