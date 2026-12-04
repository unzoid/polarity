import { afterAll, afterEach, beforeAll, expect, spyOn, test, type Mock } from "bun:test";
import { QueryClient } from "@tanstack/react-query";
import { animeQuery, fetchAnime, seasonsQuery, useAiringSchedule, type Anime } from "../../src/lib/anime/anilist";
import { readLinked } from "../../src/lib/anime/responses";
import { anilistLimiter } from "../../src/lib/net/limiter";
import { animeEntry, renderWithQuery } from "./helpers";
import { jsonRes, tick } from "./render";

const HOUR = 60 * 60_000;
const ids = [940001, 940002, 940003, 940004];
const card = (id: number) =>
  animeEntry(id, `Glass Harbor ${ids.indexOf(id) + 1}`, {
    status: "FINISHED",
    coverImage: { large: `https://art.example/cover/${id}.jpg` },
    startDate: { year: 2010 + ids.indexOf(id), month: 1, day: 1 },
  });
const near = (id: number) => {
  const i = ids.indexOf(id);
  return [...(i > 0 ? [{ relationType: "PREQUEL", id: ids[i - 1]! }] : []), ...(i < ids.length - 1 ? [{ relationType: "SEQUEL", id: ids[i + 1]! }] : [])];
};
const media = (id: number): Record<string, unknown> => ({
  ...card(id),
  relations: {
    edges: near(id).map((e) => ({
      relationType: e.relationType,
      node: { ...card(e.id), relations: { edges: near(e.id).map((n) => ({ relationType: n.relationType, node: { id: n.id, type: "ANIME", format: "TV" } })) } },
    })),
  },
});

const START = Date.now() - 3 * 24 * HOUR;
let now = START;
const asked: string[] = [];
async function answer(_url: string, init?: RequestInit) {
  const { query } = JSON.parse(String(init?.body)) as { query: string };
  asked.push(query);
  const data: Record<string, unknown> = {};
  if (query.includes("airingSchedules")) {
    data.Page = { pageInfo: { hasNextPage: false }, airingSchedules: [{ id: 1, episode: 3, airingAt: 1_800_000_000, media: { ...card(940004), popularity: 9000, isAdult: false } }] };
  }
  const asks = [...query.matchAll(/m(\d+): Media/g)].map((m) => Number(m[1]));
  if (asks.some((id) => !ids.includes(id)))
    return jsonRes({ errors: [{ message: "Not Found.", status: 404 }], data: Object.fromEntries(asks.map((id) => [`m${id}`, null])) }, 404);
  for (const id of asks) data[`m${id}`] = media(id);
  return new Response(JSON.stringify({ data }), { status: 200, headers: { "Content-Type": "application/json" } });
}

let clock: Mock<typeof Date.now>;
let fetches: Mock<typeof fetch>;
let turns: Mock<typeof anilistLimiter.take>;
beforeAll(() => {
  clock = spyOn(Date, "now").mockImplementation(() => now);
  fetches = spyOn(globalThis, "fetch").mockImplementation(answer as unknown as typeof fetch);
  turns = spyOn(anilistLimiter, "take").mockImplementation(() => Promise.resolve());
});
afterEach(() => {
  asked.length = 0;
  now = START;
});
afterAll(() => {
  clock.mockRestore();
  fetches.mockRestore();
  turns.mockRestore();
});

const walk = () => seasonsQuery(new QueryClient(), readLinked(media(940002)) as unknown as Anime).queryFn();

test("franchise links are kept a day: restart asks nothing, a day later asks again (#430)", async () => {
  expect((await walk()).order.map((c) => c.id)).toEqual(ids);
  expect(asked.length).toBeGreaterThan(0);
  asked.length = 0;
  now += 23 * HOUR;
  expect((await walk()).order.map((c) => c.id)).toEqual(ids);
  expect(asked).toEqual([]);
  now += 2 * HOUR;
  await walk();
  expect(asked.length).toBeGreaterThan(0);
});

test("an entry's page is kept a day, staleTime is 24h finished / 1h airing; missing entry fails alone", async () => {
  await fetchAnime(940003);
  expect(asked.length).toBe(1);
  now += 23 * HOUR;
  expect(animeQuery(940003).initialData()?.id).toBe(940003);
  now += 2 * HOUR;
  expect(animeQuery(940003).initialData()).toBeUndefined();
  const { staleTime } = animeQuery(940003);
  expect(staleTime({ state: { data: { status: "FINISHED" } as Anime } })).toBe(24 * HOUR);
  expect(staleTime({ state: { data: { status: "RELEASING" } as Anime } })).toBe(HOUR);

  asked.length = 0;
  const [found, missing] = await Promise.allSettled([fetchAnime(940001), fetchAnime(949999)]);
  expect(found.status === "fulfilled" && found.value.id).toBe(940001);
  expect(missing.status).toBe("rejected");
  expect(asked.length).toBe(3);
});

test("the airing schedule is kept an hour", async () => {
  const shown: number[][] = [];
  const Schedule = () => {
    const { data } = useAiringSchedule(1_799_990_000, 1_800_076_400);
    if (data) shown.push(data.map((s) => s.media.id));
    return null;
  };
  const open = async () => {
    const v = await renderWithQuery(<Schedule />);
    await tick(30);
    await v.unmount();
  };
  await open();
  expect(asked.length).toBe(1);
  asked.length = 0;
  now += 59 * 60_000;
  shown.length = 0;
  await open();
  expect(asked).toEqual([]);
  expect(shown[0]).toEqual([940004]);
  now += 2 * 60_000;
  await open();
  expect(asked.length).toBe(1);
});
