import { expect, test } from "bun:test";
import { createBatcher, mediaBatchQuery, SplitBatch, TooComplex } from "../src/lib/anime/batch";

const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));

test("batching coalesces concurrent asks, caps size, respects priority, and separates spaced calls (#430, #380)", async () => {
  const s1: number[][] = [];
  const b1 = createBatcher<string>({ max: 10, wait: 5, send: async (ids) => (s1.push(ids), new Map(ids.map((id) => [id, `entry ${id}`]))) });
  expect(await Promise.all([b1.ask(1), b1.ask(2), b1.ask(3), b1.ask(2)])).toEqual(["entry 1", "entry 2", "entry 3", "entry 2"]);
  expect(s1).toEqual([[1, 2, 3]]);

  const s2: number[][] = [];
  const b2 = createBatcher<number>({ max: 3, wait: 5, send: async (ids) => (s2.push(ids), new Map(ids.map((id) => [id, id * 10]))) });
  expect(await Promise.all([1, 2, 3, 4, 5, 6, 7].map((id) => b2.ask(id)))).toEqual([10, 20, 30, 40, 50, 60, 70]);
  expect(s2).toEqual([[1, 2, 3], [4, 5, 6], [7]]);

  const s3: number[][] = [];
  const b3 = createBatcher<number>({ max: 8, wait: 5, send: async (ids) => (s3.push(ids), new Map(ids.map((id) => [id, id]))) });
  await b3.ask(1); await tick(10); await b3.ask(2);
  expect(s3).toEqual([[1], [2]]);

  const s4: [number[], number | undefined][] = [];
  const b4 = createBatcher<number>({ max: 10, wait: 5, send: async (ids, p) => (s4.push([ids, typeof p === "function" ? p() : p]), new Map(ids.map((id) => [id, id]))) });
  await Promise.all([b4.ask(1, 1), b4.ask(2, 2), b4.ask(3, 2), b4.ask(2, 1)]);
  expect(s4).toEqual([[[1], 1], [[2, 3], 1]]);

  expect(mediaBatchQuery([11, 22], "id title { romaji }")).toBe("query { m11: Media(id: 11, type: ANIME) { id title { romaji } } m22: Media(id: 22, type: ANIME) { id title { romaji } } }");
});

test("splits on TooComplex and SplitBatch, isolates missing entries, and propagates transport errors", async () => {
  const s1: number[][] = [];
  const b1 = createBatcher<number>({
    max: 8, wait: 5,
    send: async (ids) => { s1.push(ids); if (ids.length > 2) throw new TooComplex("Max query complexity exceeded"); return new Map(ids.map((id) => [id, id])); },
  });
  expect(await Promise.all([1, 2, 3, 4, 5].map((id) => b1.ask(id)))).toEqual([1, 2, 3, 4, 5]);
  expect(s1).toEqual([[1, 2, 3, 4, 5], [1, 2], [3, 4, 5], [3], [4, 5]]);

  const b2 = createBatcher<number>({ max: 8, wait: 5, send: async (ids) => new Map(ids.filter((id) => id !== 2).map((id) => [id, id])) });
  const [one, two] = await Promise.allSettled([b2.ask(1), b2.ask(2)]);
  expect([one, two.status]).toEqual([{ status: "fulfilled", value: 1 }, "rejected"]);

  const down = createBatcher<number>({ max: 8, wait: 5, send: async () => Promise.reject(new Error("AniList answered 500")) });
  expect((await Promise.allSettled([down.ask(1), down.ask(2)])).map((r) => r.status)).toEqual(["rejected", "rejected"]);

  const s3: number[][] = [];
  const b3 = createBatcher<number>({
    max: 8, wait: 5,
    send: async (ids) => { s3.push(ids); if (ids.includes(3) && ids.length > 1) throw new SplitBatch("whole batch left out"); return new Map(ids.filter((id) => id !== 3).map((id) => [id, id])); },
  });
  expect((await Promise.allSettled([1, 2, 3, 4].map((id) => b3.ask(id)))).map((r) => r.status)).toEqual(["fulfilled", "fulfilled", "rejected", "fulfilled"]);
  expect(s3).toEqual([[1, 2, 3, 4], [1, 2], [3, 4], [3], [4]]);
});
