import { afterEach, expect, test } from "bun:test";
import { AnimeRelated } from "../../src/components/anime/AnimeRelated";
import type { Anime } from "../../src/lib/anime";
import { animeEntry, renderWithQuery } from "./helpers";
import { jsonRes, stubFetch, tick } from "./render";

const card = (id: number, english: string) => animeEntry(id, english, { coverImage: {}, chain: [] });
const shows = ["Paleblade", "Elsewind", "Kazeori", "Lantern Keepers", "Mr. Pebble", "Sky Lantern", "Arashi", "Garasu", "Hoshizora", "Tsukimi", "Yukihana"];
const page = (names: string[], hasNextPage: boolean, from: number) => ({
  nodes: names.map((n, i) => ({ rating: 100 - i, mediaRecommendation: card(from + i, n) })),
  hasNextPage,
});
const anime = (hasNextPage: boolean): Anime => ({
  ...card(1, "Tower of Glass"),
  relations: { edges: [] },
  recommendations: {
    nodes: [...Array.from({ length: 20 }, (_, i) => ({ rating: 500, mediaRecommendation: card(100 + i, `Tower of Glass Season ${i + 2}`) })), ...page(shows.slice(0, 3), false, 10).nodes],
    hasNextPage,
  },
}) as unknown as Anime;

let restoreFetch: (() => void) | undefined;
afterEach(() => restoreFetch?.());

function fakeAniList() {
  const asked: string[] = [];
  restoreFetch = stubFetch(async (_url, init) => {
    asked.push(JSON.parse(String(init.body)).query);
    return jsonRes({ data: { Media: { recommendations: { pageInfo: { hasNextPage: false }, nodes: page(shows.slice(3), false, 20).nodes } } } });
  });
  return asked;
}

const titles = (root: HTMLElement) => [...root.querySelectorAll(".row")].find((r) => r.textContent?.includes("If You Liked This"))!;

test("If You Liked This skips own seasons, fetches page 2 when too few remain, and stops when no more pages (#191)", async () => {
  const asked = fakeAniList();
  const a = await renderWithQuery(<AnimeRelated anime={anime(true)} />, { router: true });
  await tick(30);
  expect(asked).toHaveLength(1);
  expect(asked[0]).toContain("page: 2");
  const row = titles(a.container);
  expect(row.textContent).not.toContain("Tower of Glass");
  for (const name of shows) expect(row.textContent).toContain(name);
  await a.unmount();

  asked.length = 0;
  const b = await renderWithQuery(<AnimeRelated anime={anime(false)} />, { router: true });
  await tick(30);
  expect(asked).toEqual([]);
  expect(titles(b.container).textContent).toContain("Paleblade");
});
