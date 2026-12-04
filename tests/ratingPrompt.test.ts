import { describe, expect, test } from "bun:test";
import "./storageStub";
import { memoryStorage } from "./helpers/stubs";
import { dismissRating, lastReleased, ratingDismissed, shouldAskRating, type RatingAskState } from "../src/lib/playback/ratingPrompt";
import type { Meta } from "../src/lib/types";

const film: RatingAskState = {
  enabled: true, ended: true, type: "movie", lastReleased: true, nextUp: false, follower: false,
  local: false, link: false, shuffle: false, dismissed: false, services: [{ linked: true, known: true, rating: null }],
};
const past = "2000-01-01T00:00:00.000Z", future = "2999-01-01T00:00:00.000Z";
const show: Meta = {
  id: "tt0000003", type: "series", name: "The Example Show",
  videos: [
    { id: "s0e1", title: "Special", season: 0, episode: 1, released: past },
    { id: "s1e1", title: "One", season: 1, episode: 1, released: past },
    { id: "s1e2", title: "Two", season: 1, episode: 2, released: past },
    { id: "s1e3", title: "Three", season: 1, episode: 3, released: future },
  ],
};

describe("ratingPrompt", () => {
  test("shouldAskRating respects ended, lastReleased, blockers, and service rating states", () => {
    expect(shouldAskRating(film)).toBe(true);
    expect(shouldAskRating({ ...film, ended: false })).toBe(false);
    expect(shouldAskRating({ ...film, type: "series", lastReleased: true })).toBe(true);
    expect(shouldAskRating({ ...film, type: "series", lastReleased: false })).toBe(false);
    for (const k of ["nextUp", "follower", "local", "link", "shuffle", "dismissed"] as const) {
      expect([k, shouldAskRating({ ...film, [k]: true })]).toEqual([k, false]);
    }
    expect(shouldAskRating({ ...film, enabled: false })).toBe(false);
    expect(shouldAskRating({ ...film, services: [] })).toBe(false);
    expect(shouldAskRating({ ...film, services: [{ linked: false, known: true, rating: null }] })).toBe(false);
    expect(shouldAskRating({ ...film, services: [{ linked: true, known: true, rating: 7 }] })).toBe(false);
    expect(shouldAskRating({ ...film, services: [{ linked: true, known: true, rating: null }, { linked: true, known: true, rating: 9 }] })).toBe(false);
    expect(shouldAskRating({ ...film, services: [{ linked: true, known: false, rating: null }] })).toBe(false);
    expect(shouldAskRating({ ...film, services: [{ linked: true, known: true, rating: null }, { linked: false, known: false, rating: 9 }] })).toBe(true);
  });

  test("lastReleased and dismissed persistence", () => {
    expect([lastReleased(show, "s1e2"), lastReleased(show, "s1e1"), lastReleased(show, "s0e1"), lastReleased(show, "nope"), lastReleased(undefined, "s1e2")])
      .toEqual([true, false, false, false, false]);

    const s = memoryStorage();
    expect(ratingDismissed("tt0000001", s)).toBe(false);
    dismissRating("tt0000001", s);
    dismissRating("tt0000002", s);
    dismissRating("tt0000001", s);
    expect([ratingDismissed("tt0000001", s), ratingDismissed("tt0000003", s)]).toEqual([true, false]);
    expect(JSON.parse(s.m.get("polar.ratingDismissed")!)).toEqual(["tt0000002", "tt0000001"]);
    expect(ratingDismissed("tt0000001", { getItem: () => "{oops", setItem: () => {} })).toBe(false);
  });
});
