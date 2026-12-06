import { expect, test } from "bun:test";
import type { AnimeCard, MediaFormat } from "../src/lib/anime/anilist";
import { animeArt, franchiseArt, type AniZip } from "../src/lib/anime/anizip";
import { artTitle, pageArtSource } from "../src/lib/anime/pageArt";
import { bannerBase } from "../src/lib/anime/franchiseBanner";

const entry = (id: number, format: MediaFormat, year: number): AnimeCard => ({
  id, title: { romaji: `Kumohane ${id}` },
  coverImage: { extraLarge: `https://art.example/${id}/cover.jpg` },
  bannerImage: `https://art.example/${id}/banner.jpg`,
  format, startDate: { year, month: 1, day: 1 },
});
const s1 = entry(1, "TV", 2019), s2 = entry(2, "TV", 2020), film = entry(3, "MOVIE", 2021);
const chain = [s1, s2, film];
const zipOf = (id: number) => ({
  images: [{ coverType: "Fanart", url: `https://art.example/${id}/fanart.jpg` }, { coverType: "Clearlogo", url: `https://art.example/${id}/logo.png` }],
  episodes: {}, mappings: {},
}) as unknown as AniZip;
const metaOf = (imdb: string) => ({ background: `https://art.example/${imdb}/background.jpg`, logo: `https://art.example/${imdb}/logo.png` });

type Event = "walk" | "listed tv" | "listed film" | "links" | "hero" | "zip" | "meta";
const EVENTS: Event[] = ["walk", "listed tv", "listed film", "links", "hero", "zip", "meta"];
function allOrders<T>(items: readonly T[]): T[][] {
  const a = [...items];
  const n = a.length;
  const c = new Int32Array(n);
  const out: T[][] = [[...a]];
  let i = 0;
  while (i < n) {
    if (c[i] < i) {
      const swap = i % 2 === 0 ? 0 : c[i];
      const tmp = a[swap];
      a[swap] = a[i];
      a[i] = tmp;
      out.push([...a]);
      c[i]++;
      i = 0;
    } else {
      c[i] = 0;
      i++;
    }
  }
  return out;
}
const ALL_ORDERS = allOrders(EVENTS);
interface Visit { listed: Record<number, string | null>; stored: Record<number, string>; plays: Record<number, string | null>; }

function drawn(opened: AnimeCard, order: Event[], visit: Visit) {
  const done = new Set<Event>(), frames: string[] = [];
  for (const e of order) {
    done.add(e);
    const linked = (id: number) =>
      done.has("links") && done.has(id === film.id ? "listed film" : "listed tv") ? (visit.stored[id] ?? visit.listed[id] ?? null) : undefined;
    const found = done.has("walk") ? chain : undefined;
    const base = { separate: false, seasonsLoading: !found, found, shown: opened, active: opened.id, separateFirst: undefined, linked };
    const src0 = pageArtSource({ ...base, played: undefined });
    const hero = done.has("hero") && src0.hero !== undefined ? { of: src0.hero, id: visit.plays[src0.hero] ?? null } : undefined;
    const src = pageArtSource({ ...base, played: hero });
    const first = src.first ?? opened;
    const tt = !!src.imdb?.startsWith("tt");
    const art = franchiseArt({
      imdb: src.imdb, meta: tt && done.has("meta") ? metaOf(src.imdb!) : undefined, metaLoading: tt && !done.has("meta"),
      first: animeArt(first, done.has("zip") ? zipOf(first.id) : undefined), firstLoading: !!src.first && !done.has("zip"),
    });
    if (art.background || art.logo) frames.push(`${art.background} ${art.logo}`);
  }
  return frames;
}

function artOfEveryOrder(visit: Visit) {
  const seen = new Set<string>();
  let checked = 0;
  for (const opened of chain) {
    for (const order of ALL_ORDERS) {
      const frames = drawn(opened, order, visit);
      const first = frames[0];
      if (!first || frames.some((f) => f !== first)) {
        throw new Error(`inconsistent art frames for entry ${opened.id} in order [${order.join(", ")}]: ${JSON.stringify(frames)}`);
      }
      seen.add(first);
      checked++;
    }
  }
  expect(checked).toBe(chain.length * ALL_ORDERS.length);
  return [...seen];
}

test("every answer arrival order draws one consistent art frame (#339)", () => {
  const plays = { [s1.id]: "tt0000100", [s2.id]: "tt0000100", [film.id]: "tt0000199" };
  const unlinked = { 1: null, 2: null, 3: null };
  const first = artOfEveryOrder({ listed: unlinked, stored: {}, plays });
  expect(first).toEqual([`${metaOf("tt0000100").background} ${metaOf("tt0000100").logo}`]);
  expect(artOfEveryOrder({ listed: unlinked, stored: { 1: "tt0000100", 3: "tt0000199" }, plays })).toEqual(first);
  expect(artOfEveryOrder({ listed: { 1: "tt0000300", 2: "tt0000300", 3: "tt0000399" }, stored: {}, plays: { 1: "tt0000300", 2: "tt0000300", 3: "tt0000399" } }))
    .toEqual([`${metaOf("tt0000300").background} ${metaOf("tt0000300").logo}`]);
  expect(artOfEveryOrder({ listed: unlinked, stored: {}, plays: {} })).toEqual(["https://art.example/1/fanart.jpg https://art.example/1/logo.png"]);
});

test("separate seasons keep own art and mismatched hero ids are ignored", () => {
  const sep = { separate: true, seasonsLoading: false, found: undefined, shown: s2, active: s2.id };
  expect(pageArtSource({ ...sep, separateFirst: false, linked: () => "tt0000100", played: { of: s2.id, id: "tt0000100" } }))
    .toMatchObject({ first: s2, imdb: null, firstEntry: false });
  expect(pageArtSource({ ...sep, separateFirst: undefined, linked: () => null, played: undefined }).imdb).toBeUndefined();

  const wrong = pageArtSource({ separate: false, seasonsLoading: false, found: chain, shown: film, active: film.id, separateFirst: undefined, linked: () => null, played: { of: film.id, id: "tt0000199" } });
  expect(wrong.hero).toBe(s1.id);
  expect(wrong.imdb).toBeUndefined();
});

const banner = (card: AnimeCard, seasons: AnimeCard[], linked: (id: number) => string | null | undefined, plays: Record<number, string | null>) => {
  const b = bannerBase(card, seasons.map((c, i) => ({ card: c, label: `Season ${i + 1}` })), linked, (t) => t.romaji ?? "");
  return b && artTitle(b.linked, plays[b.base.id]);
};
const page = (opened: AnimeCard, seasons: AnimeCard[], linked: (id: number) => string | null | undefined, plays: Record<number, string | null>) => {
  const at = (played?: { of: number; id: string | null }) =>
    pageArtSource({ separate: false, seasonsLoading: false, found: seasons.length > 1 ? seasons : undefined, shown: opened, active: opened.id, separateFirst: undefined, linked, played });
  const e = at().first!;
  return at({ of: e.id, id: plays[e.id] ?? null }).imdb;
};

test("banner and page agree on art source, backdrop, and fallback logos (#371)", () => {
  const airing = entry(7, "TV", 2026);
  const none = () => null;
  for (const plays of [{ 7: "tt0000700" }, { 7: "kitsu:7" }, { 7: null }]) {
    expect(banner(airing, [airing], none, plays)).toBe(page(airing, [airing], none, plays));
  }
  expect(page(airing, [airing], none, { 7: "tt0000700" })).toBe("tt0000700");
  expect(page(airing, [airing], none, { 7: "kitsu:7" })).toBeNull();

  const plays = { [s1.id]: "tt0000100", [s2.id]: "tt0000200" };
  for (const opened of [s1, s2]) expect(page(opened, [s1, s2], none, plays)).toBe(banner(s2, [s1, s2], none, plays));
  expect(banner(s2, [s1, s2], none, plays)).toBe("tt0000100");
  const linked = (id: number) => (id === s1.id ? "tt0000111" : null);
  expect(banner(s2, [s1, s2], linked, plays)).toBe("tt0000111");
  expect(page(s2, [s1, s2], linked, plays)).toBe("tt0000111");

  const meta = { background: "https://art.example/tt0000700/background.jpg", logo: "https://art.example/tt0000700/cover.jpg" };
  const art = (imdb: string | null | undefined) => franchiseArt({ imdb, meta, metaLoading: false, first: animeArt(airing, zipOf(airing.id)) });
  const onBanner = art(banner(airing, [airing], none, { 7: "tt0000700" }));
  expect(onBanner).toEqual(art(page(airing, [airing], none, { 7: "tt0000700" })));
  expect(onBanner.logos).toEqual([meta.logo, "https://art.example/7/logo.png"]);
});
