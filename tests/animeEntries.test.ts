import { describe, expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";
import { entryMeta, entryStore, runsOf } from "../src/lib/anime/entries";
import { cardsShown } from "../src/lib/anime/franchise";
import type { AnimeCard } from "../src/lib/anime/anilist";

const eps = (title: string, season: number, from: number, to: number, number = 1): [string, number][] =>
  Array.from({ length: to - from + 1 }, (_, i) => [`${title}:${season}:${from + i}`, number + i]);
const tower = { english: "Tower of Glass" }, tower2 = { english: "Tower of Glass Season 2" }, towerB = { english: "Tower of Glass Part 2" };

describe("anime entries & franchise cards (#22, #194)", () => {
  test("runsOf compresses consecutive episodes and drops gaps/duplicates/other titles", () => {
    expect(runsOf("tt0000101", eps("tt0000101", 1, 1, 12))).toEqual([[1, 1, 12, 1]]);
    expect(runsOf("tt0000101", eps("tt0000101", 1, 13, 24))).toEqual([[1, 13, 24, 1]]);
    expect(runsOf("tt0000101", [
      ...eps("tt0000101", 1, 1, 3), ["tt0000101:1:5", 5], ["tt0000101:1:6", 9],
      ["tt0000101:2:1", 10], ["tt0000101:2:1", 10], ["tt0000999:1:1", 1], ["tt0000101", 1],
    ])).toEqual([[1, 1, 3, 1], [1, 5, 5, 5], [1, 6, 6, 9], [2, 1, 1, 10]]);
    expect(runsOf("kitsu:12", [["kitsu:12:1", 1], ["kitsu:12:2", 2]])).toEqual([[0, 1, 2, 1]]);
  });

  test("entryStore persists runs, resolves overlapping claims by recency, and tolerates corruption", () => {
    const disk = memoryStorage();
    const s = entryStore(disk, () => 1);
    s.remember("tt0000101", 11, { title: tower, cover: "https://media.example.com/1.jpg" }, eps("tt0000101", 1, 1, 12));
    s.remember("tt0000101", 12, { title: towerB }, eps("tt0000101", 1, 13, 24));
    s.remember("tt0000101", 13, { title: tower2 }, eps("tt0000101", 2, 1, 12, 1));
    const again = entryStore(disk);
    expect(again.entryAt("tt0000101:1:3")).toEqual({ anilist: 11, title: tower, cover: "https://media.example.com/1.jpg", number: 3 });
    expect(again.entryAt("tt0000101:1:14")).toEqual({ anilist: 12, title: towerB, cover: undefined, number: 2 });
    expect([again.entryAt("tt0000101:2:12")?.anilist, again.entryAt("tt0000101:3:1"), again.entryAt("tt0000102:1:1"), again.entryAt("tt0000101")]).toEqual([13, undefined, undefined, undefined]);
    expect([again.entry("tt0000101", 12)?.runs, again.entry("tt0000101", 99)]).toEqual([[[1, 13, 24, 1]], undefined]);

    let t = 1;
    const ov = entryStore(memoryStorage(), () => t);
    ov.remember("tt0000101", 11, { title: tower }, eps("tt0000101", 1, 1, 24));
    t = 2;
    ov.remember("tt0000101", 12, { title: towerB }, eps("tt0000101", 1, 13, 24));
    expect([ov.entryAt("tt0000101:1:20")?.anilist, ov.entryAt("tt0000101:1:2")?.anilist]).toEqual([12, 11]);

    const bad = memoryStorage([["polar.animeEntries.v1", JSON.stringify({ tt0000101: { "11": { title: tower, runs: [[1, 1, 12, 1], ["x"]], at: 1 }, bad: { title: tower, runs: [] } }, tt0000102: 5 })]]);
    const bs = entryStore(bad);
    expect([bs.entry("tt0000101", 11)?.runs, bs.entryAt("tt0000101:1:12")?.number]).toEqual([[[1, 1, 12, 1]], 12]);
  });

  test("entryMeta scopes videos/banner (keeping legacy background) and cardsShown groups franchises", () => {
    const video = (season: number, episode: number) => ({ id: `tt0000101:${season}:${episode}`, title: `Episode ${episode}`, season, episode });
    const meta = { id: "tt0000101", name: "Tower of Glass", poster: "https://media.example.com/show.jpg", background: "https://media.example.com/show-bg.jpg", logo: "https://media.example.com/logo.png", videos: [video(1, 12), video(1, 13), video(1, 24), video(2, 1)] };
    const s = entryStore(memoryStorage());
    s.remember("tt0000101", 12, { title: towerB, cover: "https://media.example.com/2.jpg", banner: "https://media.example.com/2-bg.jpg" }, eps("tt0000101", 1, 13, 24));
    const page = entryMeta(meta, s.entry("tt0000101", 12)!, "Tower of Glass Part 2");
    expect([page.name, page.poster, page.background, page.logo]).toEqual(["Tower of Glass Part 2", "https://media.example.com/2.jpg", "https://media.example.com/2-bg.jpg", undefined]);
    expect(page.videos.map((v) => [v.id, v.season, v.episode])).toEqual([["tt0000101:1:13", 1, 1], ["tt0000101:1:24", 1, 12]]);

    const legacy = memoryStorage([["polar.animeEntries.v1", JSON.stringify({ tt0000101: { 12: { title: towerB, cover: "https://media.example.com/2.jpg", runs: [[1, 13, 24, 1]], at: 1 } } })]]);
    const rec = entryStore(legacy).entry("tt0000101", 12)!;
    expect(rec.banner).toBeUndefined();
    expect(entryMeta({ name: "Tower of Glass", background: "https://media.example.com/show-bg.jpg", videos: [] }, rec, "Tower of Glass Part 2").background).toBe("https://media.example.com/show-bg.jpg");

    const card = (id: number, english: string, chain: number[] = []): AnimeCard => ({ id, title: { english }, coverImage: {}, chain });
    const list = [card(1, "Tower of Glass", [2]), card(2, "Tower of Glass Season 2", [1]), card(3, "Paper Moon")];
    expect(cardsShown(list, false).map((a) => a.id)).toEqual([1, 3]);
    expect(cardsShown(list, true).map((a) => a.id)).toEqual([1, 2, 3]);
  });
});
