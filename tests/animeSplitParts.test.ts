import "./storageStub";
import { describe, expect, test } from "bun:test";
import type { Anime, ChainLink } from "../src/lib/anime/anilist";
import type { AniZip } from "../src/lib/anime/anizip";
import { animeEpisodes } from "../src/lib/anime/episodes";
import { walkSeasons } from "../src/lib/anime/seasons";
import { entryZip, prequelOf, sameSplitEntry } from "../src/lib/anime/splitParts";
import { ownEpisodeName } from "../src/lib/format";
import { animeImdb, withoutPart, type Links, type Lookup } from "../src/lib/anime/search";
import type { MetaPreview, SearchResults, Video } from "../src/lib/types";

const NOW = Date.parse("2026-11-06T12:00:00Z");
const WEEK = 7 * 86_400_000;
const FIRST = Date.parse("2026-03-19T07:00:00Z");
const SECOND = Date.parse("2026-09-25T07:00:00Z");
const at = (i: number) => SECOND + i * WEEK;

function entry(id: number, title: string, format: "TV" | "ONA", episodes: number | null, prequel?: number, sequel?: number): ChainLink {
  const edges: ChainLink["relations"]["edges"] = [
    ...(prequel ? [{ relationType: "PREQUEL", node: { id: prequel, type: "ANIME", format: "TV" } }] : []),
    ...(sequel ? [{ relationType: "SEQUEL", node: { id: sequel, type: "ANIME", format: "ONA" } }] : []),
  ];
  return { id, format, episodes, title: { romaji: title, english: null, native: null }, relations: { edges } } as unknown as ChainLink;
}

const s1 = entry(1, "Kestrel Hollow", "TV", 12, undefined, 2);
const s2 = entry(2, "Kestrel Hollow: Iron Trail", "TV", 12, 1, 3);
const leg1 = entry(3, "Kestrel Hollow: Iron Trail - 1st Leg", "ONA", 1, 2, 4);
const leg2 = entry(4, "Kestrel Hollow: Iron Trail - 2nd & 3rd Leg", "ONA", 11, 3);

const leg1Zip: AniZip = {
  mappings: { anilist_id: 3, imdb_id: "tt0000001", kitsu_id: 30, mal_id: 300, thetvdb_id: 10 },
  episodes: Object.fromEntries(Array.from({ length: 12 }, (_, i) => {
    const n = i + 1;
    return [String(n), { episode: String(n), seasonNumber: 3, episodeNumber: n, airDateUtc: new Date(n === 1 ? FIRST : at(n - 2)).toISOString(), title: { en: `Trail ${n}` } }];
  })),
};
const leg2Zip: AniZip = { mappings: { anilist_id: 4, type: "ONA" }, episodes: {} };

const videos: Video[] = Array.from({ length: 12 }, (_, i) => ({
  id: `tt0000001:3:${i + 1}`, title: "", season: 3, episode: i + 1,
  released: new Date(i === 0 ? FIRST : at(i - 1)).toISOString().slice(0, 10),
}));
const page = (card: ChainLink, over: Partial<Anime>): Anime =>
  ({ ...card, relations: { edges: card.relations.edges.map((e) => ({ ...e, node: { ...e.node, title: {} } })) }, ...over }) as unknown as Anime;
const leg1Page = page(leg1, { status: "FINISHED", startDate: { year: 2026, month: 3, day: 19 }, endDate: { year: 2026, month: 3, day: 19 }, airingSchedule: { nodes: [] } });
const leg2Page = page(leg2, {
  status: "RELEASING", startDate: { year: 2026, month: 9, day: 25 },
  airingSchedule: { nodes: Array.from({ length: 11 }, (_, i) => ({ episode: i + 1, airingAt: Math.floor((at(i) + 9 * 3_600_000) / 1000) })) },
});

describe("a franchise's newest part split into two entries", () => {
  test("the short first part is a season of its own, in order", async () => {
    const all = new Map([s1, s2, leg1, leg2].map((e) => [e.id, e]));
    const walk = await walkSeasons(s2, async (id) => all.get(id)!);
    expect(walk.seasons.map((s) => [s.card.id, s.label])).toEqual([[1, "Season 1"], [2, "Season 2"], [3, "Season 3"], [4, "Season 4"]]);
  });

  test("only parts that share a title once the part name is gone are one split entry", () => {
    expect(sameSplitEntry(leg1, leg2)).toBe(true);
    expect(sameSplitEntry(s2, leg1)).toBe(false);
    expect(sameSplitEntry(entry(9, "Kestrel Hollow - Lanterns", "ONA", 1), s1)).toBe(false);
  });

  test("first and second parts list their own episodes from the shared record, preserving unknown records", () => {
    expect(animeEpisodes({ anime: leg1Page, zip: entryZip(leg1Page, leg1Zip), videos, imdb: "tt0000001", titles: "english", now: NOW })
      .map((e) => [e.number, e.video?.id, e.title])).toEqual([[1, "tt0000001:3:1", "Trail 1"]]);

    expect(prequelOf(leg2Page)).toBe(3);
    const zip = entryZip(leg2Page, leg2Zip, leg1Zip);
    expect(zip?.mappings).toEqual({ anilist_id: 4, imdb_id: "tt0000001", themoviedb_id: undefined, thetvdb_id: 10, type: undefined });
    const eps = animeEpisodes({ anime: leg2Page, zip, videos, imdb: zip?.mappings.imdb_id ?? undefined, titles: "english", now: NOW });
    expect(eps.map((e) => e.number)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    expect(eps.slice(0, 7).map((e) => [e.number, e.video?.id, e.upcoming, e.title])).toEqual(
      Array.from({ length: 7 }, (_, i) => [i + 1, `tt0000001:3:${i + 2}`, i === 6, `Trail ${i + 2}`]),
    );
    expect(entryZip(leg2Page, leg2Zip, { ...leg1Zip, episodes: { "1": leg1Zip.episodes["1"] } })).toBe(leg2Zip);
    expect(entryZip(leg2Page, undefined, leg1Zip)).toBeUndefined();
  });
});

const PART = "tt0000002";
const partVideos: Video[] = Array.from({ length: 12 }, (_, i) => ({
  id: `${PART}:1:${i + 1}`, title: "", season: 1, episode: i + 1,
  released: `${new Date((i === 0 ? FIRST : at(i - 1)) - (i === 4 ? 86_400_000 : 0)).toISOString().slice(0, 10)}T00:00:00.000Z`,
}));
const mainVideos = (withPart: boolean): Video[] => [
  ...[1, 2].flatMap((season) => Array.from({ length: 12 }, (_, i) => ({
    id: `tt0000001:${season}:${i + 1}`, title: "", season, episode: i + 1, released: `${2018 + season}-04-0${(i % 9) + 1}`,
  }))),
  ...(withPart ? videos : []),
];
const partFound = { "IRON TRAIL Kestrel Hollow": [{ id: PART, type: "series", name: "Iron Trail: Kestrel Hollow", releaseInfo: "2026-" } as MetaPreview] };
function catalog(main: Video[], found: Record<string, MetaPreview[]> = partFound, partEpisodes = partVideos) {
  const searched: string[] = [];
  const lookup: Lookup = {
    search: async (q): Promise<SearchResults> => (searched.push(q), { movies: [], series: found[q] ?? [] }),
    meta: async (_t, id) => ({ id, type: "series", name: id === PART ? "Iron Trail: Kestrel Hollow" : "Kestrel Hollow", videos: id === PART ? partEpisodes : main }) as never,
  };
  return { lookup, searched };
}
const noLinks: Links = { listed: async () => null, stored: async () => undefined };
const english = (t: string) => ({ title: { romaji: null, english: t, native: null } });
const leg1Named = { ...leg1Page, ...english("IRON TRAIL Kestrel Hollow 1st Leg") };
const leg2Named = { ...leg2Page, ...english("IRON TRAIL Kestrel Hollow 2nd - 3rd Leg") };

describe("a split part IMDb lists as a series of its own (#78)", () => {
  const zip2 = entryZip(leg2Named, leg2Zip, leg1Zip);

  test("resolves the part series whether or not the main show lists its episodes", async () => {
    expect(await animeImdb(leg2Named, zip2 ?? null, catalog(mainVideos(false)).lookup, noLinks)).toEqual({ id: PART, by: "mapping" });
    const c = catalog(mainVideos(true));
    expect(await animeImdb(leg2Named, zip2 ?? null, c.lookup, noLinks)).toEqual({ id: PART, by: "mapping" });
    expect(c.searched).toEqual(["IRON TRAIL Kestrel Hollow"]);
  });

  test("first and second part episodes line up with the part series by air date", async () => {
    const eps2 = animeEpisodes({ anime: leg2Named, zip: zip2, videos: partVideos, imdb: PART, titles: "english", now: NOW });
    expect(eps2.map((e) => [e.number, e.video?.id, e.upcoming])).toEqual([
      ...Array.from({ length: 6 }, (_, i) => [i + 1, `${PART}:1:${i + 2}`, false]),
      ...Array.from({ length: 5 }, (_, i) => [i + 7, `${PART}:1:${i + 8}`, true]),
    ]);
    const zip1 = entryZip(leg1Named, leg1Zip);
    expect(await animeImdb(leg1Named, zip1 ?? null, catalog(mainVideos(true)).lookup, noLinks)).toEqual({ id: PART, by: "mapping" });
    expect(animeEpisodes({ anime: leg1Named, zip: zip1, videos: partVideos, imdb: PART, titles: "english", now: NOW }).map((e) => [e.number, e.video?.id])).toEqual([[1, `${PART}:1:1`]]);
  });

  test("mismatched dates or titles without a part name fall back to the main show", async () => {
    const other = partVideos.map((v) => ({ ...v, released: v.released?.replace("2026", "2011") }));
    expect(await animeImdb(leg2Named, zip2 ?? null, catalog(mainVideos(true), undefined, other).lookup, noLinks)).toEqual({ id: "tt0000001", by: "mapping" });
    expect(await animeImdb(leg2Named, zip2 ?? null, catalog(mainVideos(true), undefined, []).lookup, noLinks)).toEqual({ id: "tt0000001", by: "mapping" });
    const c = catalog(mainVideos(true));
    expect(await animeImdb({ ...leg2Named, ...english("Iron Trail") }, zip2 ?? null, c.lookup, noLinks)).toEqual({ id: "tt0000001", by: "mapping" });
    expect(c.searched).toEqual([]);
  });

  test.each([
    ["IRON TRAIL Kestrel Hollow 2nd - 3rd Leg", "IRON TRAIL Kestrel Hollow"],
    ["IRON TRAIL Kestrel Hollow 1st Stage", "IRON TRAIL Kestrel Hollow"],
    ["Kestrel Hollow: Iron Trail - 2nd & 3rd Leg", "Kestrel Hollow: Iron Trail"],
    ["Kestrel Hollow: Iron Trail - The Parting", "Kestrel Hollow: Iron Trail"],
    ["Kestrel Hollow 2nd Season", "Kestrel Hollow"],
    ["Kestrel Hollow Part 2", "Kestrel Hollow"],
    ["Ryokou-dan", "Ryokou-dan"],
  ])("withoutPart(%p)", (input, expected) => {
    expect(withoutPart(input)).toBe(expected);
  });
});

const guessed = (list: Video[], from: number) =>
  list.map((v) => (v.episode < from ? v : { ...v, title: `Episode #${v.season}.${v.episode}`, released: new Date(Date.parse(v.released!) - WEEK).toISOString() }));

describe("a split part's unaired episodes and placeholder names (#360)", () => {
  test("unaired episodes continue from aired ones despite guessed dates, and fall back to dates when none aired", () => {
    const zipNamed = entryZip(leg2Named, leg2Zip, leg1Zip);
    expect(animeEpisodes({ anime: leg2Named, zip: zipNamed, videos: guessed(partVideos, 9), imdb: PART, titles: "english", now: NOW })
      .map((e) => [e.number, e.video?.id])).toEqual(Array.from({ length: 11 }, (_, i) => [i + 1, `${PART}:1:${i + 2}`]));

    const zipPage = entryZip(leg2Page, leg2Zip, leg1Zip);
    expect(animeEpisodes({ anime: leg2Page, zip: zipPage, videos: guessed(videos, 9), imdb: "tt0000001", titles: "english", now: NOW })
      .map((e) => [e.number, e.video?.id])).toEqual(Array.from({ length: 11 }, (_, i) => [i + 1, `tt0000001:3:${i + 2}`]));

    expect(animeEpisodes({ anime: leg2Named, zip: zipNamed, videos: partVideos, imdb: PART, titles: "english", now: at(-2) })
      .map((e) => e.video?.id)).toEqual(Array.from({ length: 11 }, (_, i) => `${PART}:1:${i + 2}`));
  });

  test("only real names count as an episode's own", () => {
    for (const bad of ["Episode #1.9", "Episode #12.103", "Episode 9", undefined]) expect(ownEpisodeName(bad)).toBeUndefined();
    expect(ownEpisodeName("Episode #1.9: The Return")).toBe("Episode #1.9: The Return");
    expect(ownEpisodeName("The Lantern Road")).toBe("The Lantern Road");
  });
});
