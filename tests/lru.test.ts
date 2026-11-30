import { describe, expect, test } from "bun:test";
import { LruMap, LruSet } from "../src/lib/lru";

describe("LruMap & LruSet", () => {
  test("LruMap evicts the least-recently used entry once full", () => {
    const cache = new LruMap<string, number>(2);
    cache.set("a", 1).set("b", 2);
    expect(cache.get("a")).toBe(1); // "a" is now most recent; "b" is oldest
    cache.set("c", 3);
    expect(cache.has("b")).toBe(false);
    expect(cache.get("a")).toBe(1);
    expect(cache.get("c")).toBe(3);
    expect(cache.size).toBe(2);
  });

  test("LruMap distinguishes stored undefined values on get/has", () => {
    const cache = new LruMap<string, number | undefined>(2);
    cache.set("x", undefined);
    expect(cache.has("x")).toBe(true);
    expect(cache.get("x")).toBeUndefined();
  });

  test("LruSet caps growth and refreshes existing entries on add", () => {
    const seen = new LruSet<string>(2);
    seen.add("a").add("b").add("a").add("c");
    expect(seen.has("b")).toBe(false);
    expect(seen.has("a")).toBe(true);
    expect(seen.has("c")).toBe(true);
    expect(seen.size).toBe(2);
  });
});
