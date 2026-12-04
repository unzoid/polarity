import { describe, expect, test } from "bun:test";
import { discordActivity, sameActivity, type Playing } from "../src/lib/playback/discordPresence";

const now = 1_000_000;
const film: Playing = { name: "The Lantern Keepers", poster: "https://image.tmdb.org/t/p/w500/abc.jpg", paused: false, ended: false, current: 60, duration: 600, rate: 1 };
const ep: Playing = { ...film, episode: { season: 2, episode: 5, title: "The Long Night" } };

describe("Discord Rich Presence (#31, #153, #357)", () => {
  test("formats title/app/paused/rate/special/live states, buttons, and poster host allowlist", () => {
    expect([discordActivity("off", film, now), discordActivity("title", null, now), discordActivity("title", { ...film, ended: true }, now)]).toEqual([null, null, null]);
    expect(discordActivity("title", ep, now)).toEqual({ details: "The Lantern Keepers", state: "S2 E5 · The Long Night", start: now - 60_000, end: now + 540_000, image: "https://image.tmdb.org/t/p/w500/abc.jpg", imageText: "The Lantern Keepers" });
    expect(discordActivity("title", { ...film, rate: 2 }, now)).toMatchObject({ start: now - 30_000, end: now + 270_000 });

    const paused = discordActivity("title", { ...ep, paused: true }, now);
    expect([paused?.state, paused?.start, discordActivity("title", { ...film, paused: true }, now)?.state]).toEqual(["S2 E5 · The Long Night · Paused", undefined, "Paused"]);
    expect(discordActivity("app", ep, now)).toEqual({ details: "Watching on Polarity", state: undefined, start: now - 60_000, end: now + 540_000 });
    expect(discordActivity("app", { ...ep, paused: true }, now)).toEqual({ details: "Watching on Polarity", state: "Paused" });

    const watch = { watch: "https://getpolar.app/watch?type=series&id=tt0000000" };
    expect(discordActivity("title", ep, now, watch)?.buttons).toEqual([{ label: "Watch in Polarity", url: watch.watch }]);
    expect([discordActivity("app", ep, now, watch)?.buttons, discordActivity("title", ep, now)?.buttons, discordActivity("title", ep, now, watch)?.join]).toEqual([undefined, undefined, undefined]);

    expect([
      discordActivity("title", { ...film, episode: { season: 0, episode: 3 } }, now)?.state,
      discordActivity("title", { ...film, episode: { season: 1, episode: 4, title: "Episode 4" } }, now)?.state,
      discordActivity("title", { ...film, duration: Infinity }, now)?.end,
      discordActivity("title", { ...film, poster: "http://media.example.com/p.jpg" }, now)?.image,
    ]).toEqual(["Special 3", "S1 E4", undefined, undefined]);

    expect(discordActivity("title", { ...film, poster: "https://media.kitsu.app/anime/poster_images/1/medium.jpg" }, now)?.image).toBe("https://media.kitsu.app/anime/poster_images/1/medium.jpg");
    for (const poster of [
      "https://addon.example.com/TOKEN/poster/tt0000000.jpg", "https://image.tmdb.org.example.com/t/p/w500/abc.jpg",
      "https://image.tmdb.org/t/p/w500/abc.jpg?key=xxx", "https://user:xxx@image.tmdb.org/t/p/w500/abc.jpg",
      "https://image.tmdb.org:8443/t/p/w500/abc.jpg", "not a link",
    ]) {
      const a = discordActivity("title", { ...film, poster }, now);
      expect(a).not.toHaveProperty("image");
      expect(a).not.toHaveProperty("imageText");
    }
  });

  test("party join token replaces buttons and sameActivity detects meaningful changes", () => {
    const join = { party: "0f8e2c4a-1b2c-4d5e-8f90-123456789abc", secret: "A".repeat(43), members: 2, ask: true };
    const links = { watch: "https://getpolar.app/watch?type=series&id=tt0000000", join };
    for (const mode of ["title", "app"] as const) {
      const a = discordActivity(mode, ep, now, links);
      expect(a?.join).toEqual({ party: join.party, secret: join.secret, size: [2, 10], ask: true });
      expect(a?.buttons).toBeUndefined();
    }
    expect(discordActivity("app", ep, now, { join: { ...join, members: 12, ask: false } })?.join).toEqual({ party: join.party, secret: join.secret, size: [12, 13], ask: false });

    const j = discordActivity("app", ep, now, links);
    expect([
      sameActivity(j, discordActivity("app", ep, now, { join: { ...join } })),
      sameActivity(j, discordActivity("app", ep, now, { join: { ...join, secret: "B".repeat(43) } })),
      sameActivity(j, discordActivity("app", ep, now, { join: { ...join, members: 3 } })),
      sameActivity(j, discordActivity("app", ep, now, { join: { ...join, ask: false } })),
      sameActivity(j, discordActivity("app", ep, now)),
    ]).toEqual([true, false, false, false, false]);

    const a = discordActivity("title", film, now);
    expect([
      sameActivity(a, discordActivity("title", { ...film, current: 61 }, now + 1500)),
      sameActivity(a, discordActivity("title", { ...film, current: 200 }, now)),
      sameActivity(a, discordActivity("title", { ...film, paused: true }, now)),
      sameActivity(null, null), sameActivity(a, null),
    ]).toEqual([true, false, false, true, false]);
  });
});
