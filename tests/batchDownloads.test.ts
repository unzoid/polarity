import { describe, expect, test } from "bun:test";
import { batchFor, cancelBatch, pauseBatch, resumeBatch, runBatch, type BatchDeps, type Hold } from "../src/lib/library/batchDownloads";
import type { DownloadState } from "../src/lib/library/downloads";
import type { MetaPreview, RankedStream, Video } from "../src/lib/types";

const show: MetaPreview = { id: "tt0000001", type: "series", name: "The Lantern Keepers" };
const ep = (e: number): Video => ({ id: `tt0000001:1:${e}`, title: `Chapter ${e}`, season: 1, episode: e });
const source = (url?: string) => ({ stream: url ? { url } : { ytId: "x" } }) as RankedStream;

function fakeDownloads(initial: Record<string, DownloadState> = {}, ticks = 2, over: Partial<BatchDeps> = {}) {
  const state = new Map(Object.entries(initial));
  const left = new Map<string, number>();
  const log: string[] = [];
  let onSleep = () => {};
  const deps: BatchDeps = {
    sources: async (v) => (v.episode === 3 ? [source()] : [source(), source(`https://media.example.com/${v.episode}.mkv`)]),
    start: async (_, v, pick) => (log.push(`start ${v.episode} ${pick.stream.url}`), state.set(v.id, "downloading"), left.set(v.id, ticks), null),
    status: async (id) => {
      if (state.get(id) === "downloading") {
        const n = left.get(id)! - 1;
        left.set(id, n);
        if (n <= 0) state.set(id, "done");
      }
      return state.has(id) ? { state: state.get(id)!, fraction: 0.5 } : undefined;
    },
    pause: async (id) => void (log.push(`pause ${id.split(":")[2]}`), state.set(id, "paused")),
    resume: async (id) => void (log.push(`resume ${id.split(":")[2]}`), state.set(id, "downloading")),
    remove: async (id) => void (log.push(`remove ${id.split(":")[2]}`), state.delete(id)),
    sleep: async () => onSleep(),
    ...over,
  };
  return { deps, state, log, setOnSleep: (f: () => void) => (onSleep = f) };
}

describe("season and show downloads (#24)", () => {
  test("one episode at a time, skipping downloaded ones and those with no downloadable source", async () => {
    const f = fakeDownloads({ "tt0000001:1:2": "done" });
    const b = await runBatch("a", show, [ep(1), ep(2), ep(3), ep(4)], f.deps);
    expect(f.log).toEqual(["start 1 https://media.example.com/1.mkv", "start 4 https://media.example.com/4.mkv"]);
    expect(b).toMatchObject({ state: "finished", total: 4, done: 3, failed: 1 });
  });

  test("pausing pauses the episode coming down; resuming goes on", async () => {
    const f = fakeDownloads({}, 3);
    let sleeps = 0;
    f.setOnSleep(() => {
      if (++sleeps === 1) pauseBatch("b");
      if (sleeps === 3) { expect(batchFor("b")?.state).toBe("paused"); resumeBatch("b"); }
    });
    const b = await runBatch("b", show, [ep(1), ep(2)], f.deps);
    expect(f.log).toEqual(["start 1 https://media.example.com/1.mkv", "pause 1", "resume 1", "start 2 https://media.example.com/2.mkv"]);
    expect(b).toMatchObject({ state: "finished", done: 2 });
  });

  test("cancelling removes the episode coming down and starts no more; finished ones stay", async () => {
    const f = fakeDownloads({}, 2);
    let sleeps = 0;
    f.setOnSleep(() => { if (++sleeps === 2) cancelBatch("c"); });
    const b = await runBatch("c", show, [ep(1), ep(2), ep(4)], f.deps);
    expect(f.log).toEqual(["start 1 https://media.example.com/1.mkv", "start 2 https://media.example.com/2.mkv", "remove 2"]);
    expect(f.state.get("tt0000001:1:1")).toBe("done");
    expect(b).toMatchObject({ state: "cancelled", done: 1 });
  });

  test("a batch running already isn't started twice", async () => {
    const f = fakeDownloads({}, 2);
    let second: unknown;
    f.setOnSleep(() => { second ??= runBatch("d", show, [ep(1)], f.deps); });
    await runBatch("d", show, [ep(1)], f.deps);
    expect(f.log.filter((l) => l.startsWith("start"))).toHaveLength(1);
    expect(await second).toMatchObject({ state: "running" });
  });
});

describe("holds, concurrency, fallbacks, and errors", () => {
  test("a hold that waits is asked again; one that stops ends the batch; done episodes skip hold", async () => {
    const answers: (Hold | null)[] = [{ kind: "wait", reason: "Waiting for Wi-Fi" }, null, { kind: "stop", reason: "Stopped: not enough free space" }];
    const seen: (Hold | undefined)[] = [];
    const f = fakeDownloads({}, 2, { hold: async () => (seen.push(batchFor("h")?.held), answers.shift() ?? null) });
    const b = await runBatch("h", show, [ep(1), ep(2), ep(4)], f.deps);
    expect(f.log).toEqual(["start 1 https://media.example.com/1.mkv"]);
    expect(seen[1]).toMatchObject({ kind: "wait" });
    expect(b).toMatchObject({ state: "finished", done: 1, held: { kind: "stop", reason: "Stopped: not enough free space" } });

    const done = fakeDownloads({ "tt0000001:1:1": "done" }, 2, { hold: async () => ({ kind: "stop", reason: "x" }) });
    const b2 = await runBatch("i", show, [ep(1)], done.deps);
    expect(b2).toMatchObject({ state: "finished", done: 1 });
    expect(b2.held).toBeUndefined();
  });

  test("two runs over the same episode start it once", async () => {
    const f = fakeDownloads({}, 3);
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const orig = f.deps.sources;
    f.deps.sources = async (v) => (await gate, orig(v));
    f.setOnSleep(() => release());
    const [a, b] = await Promise.all([runBatch("j", show, [ep(1)], f.deps), runBatch("k", show, [ep(1)], f.deps)]);
    expect(f.log.filter((l) => l.startsWith("start"))).toEqual(["start 1 https://media.example.com/1.mkv"]);
    expect([a.done, b.done]).toEqual([1, 1]);
  });

  test("skips HLS/DASH manifests and falls back to the next direct source on failure", async () => {
    const st = new Map<string, { state: DownloadState; error?: string }>();
    const started: string[] = [];
    const f = fakeDownloads({}, 1, {
      sources: async () => ["live.m3u8", "broken.mkv", "working.mkv"].map((p) => source(`https://media.example.com/${p}`)),
      start: async (_, v, pick) => {
        started.push(pick.stream.url!);
        st.set(v.id, pick.stream.url!.includes("broken") ? { state: "failed", error: "The source link expired." } : { state: "done" });
        return null;
      },
      status: async (id) => st.get(id),
      remove: async (id) => void st.delete(id),
    });
    const b = await runBatch("fallback", show, [ep(1)], f.deps);
    expect(started).toEqual(["https://media.example.com/broken.mkv", "https://media.example.com/working.mkv"]);
    expect(b).toMatchObject({ state: "finished", done: 1, failed: 0 });
  });

  test("cancelling while finding sources starts nothing; low disk space stops batch immediately", async () => {
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const started: string[] = [];
    const cancel = fakeDownloads({}, 1, {
      sources: async () => (await gate, [source("https://media.example.com/1.mkv")]),
      start: async (_, __, pick) => (started.push(pick.stream.url!), null),
    });
    const run = runBatch("cancel-early", show, [ep(1), ep(2)], cancel.deps);
    cancelBatch("cancel-early");
    release();
    expect((await run).state).toBe("cancelled");
    expect(started).toEqual([]);

    const st = new Map<string, { state: DownloadState; error?: string }>();
    const eps: number[] = [];
    const full = fakeDownloads({}, 1, {
      sources: async (v) => [source(`https://media.example.com/${v.episode}.mkv`)],
      start: async (_, v) => (eps.push(v.episode), st.set(v.id, { state: "failed", error: "Low disk space (over 95% full)." }), null),
      status: async (id) => st.get(id),
    });
    const b = await runBatch("disk-full", show, [ep(1), ep(2), ep(3)], full.deps);
    expect(eps).toEqual([1]);
    expect(b.failed).toBe(1);
    expect(b.lastError).toContain("Low disk space");
    expect(b.held).toEqual({ kind: "stop", reason: "Low disk space (over 95% full)." });
  });
});
