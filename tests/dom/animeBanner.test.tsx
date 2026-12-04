import { afterEach, expect, spyOn, test } from "bun:test";
import { slidesReady, useFranchiseBanners, type Anime, type AnimeCard as Media, type BannerArt, type SeasonWalk } from "../../src/lib/anime";
import { rowPriority } from "../../src/lib/anime/anilist";
import { keys } from "../../src/lib/net";
import { anilistLimiter, Limiter, PRIORITY, type Priority } from "../../src/lib/net/limiter";
import { setPrefs } from "../../src/lib/settings/prefs";
import { animeEntry, makeQueryClient, renderWithQuery } from "./helpers";
import { tick } from "./render";

const entry = (id: number, name: string, year: number) => animeEntry(id, name, { startDate: { year, month: 1, day: 1 } });
const s1 = entry(920001, "Lantern Coast", 2017);
const s2 = entry(920002, "Lantern Coast Season 2", 2019);
const series = "tt0000920";
const general = { background: "https://art.example/background/tt0000920.jpg", logo: "https://art.example/logo/tt0000920.png" };
const walk: SeasonWalk = { seasons: [{ card: s1, label: "Season 1" }, { card: s2, label: "Season 2" }], order: [s1, s2], complete: true };

function client() {
  const qc = makeQueryClient([[keys.animeLinks, []], [keys.meta("series", series), { id: series, type: "series", name: "Lantern Coast", ...general }]]);
  for (const e of [s1, s2]) {
    qc.setQueryData(keys.anime.media(e.id), { ...e, relations: { edges: [] } } as unknown as Anime);
    qc.setQueryData(keys.anime.seasons(e.id), walk);
    qc.setQueryData(keys.anime.listedImdb(e.id), series);
    qc.setQueryData(keys.aniZip(e.id), { mappings: {}, episodes: {}, images: [] });
  }
  return qc;
}

async function banners(cards: Media[], qc = client(), priority?: Priority, first?: Priority) {
  let out: (BannerArt | null | undefined)[] | undefined;
  function Probe() {
    out = useFranchiseBanners(cards, priority, first);
    return null;
  }
  const { unmount } = await renderWithQuery(<Probe />, { qc });
  await tick(20);
  await unmount();
  return out;
}

function holdAniList() {
  const asked: Priority[] = [];
  const take = spyOn(anilistLimiter, "take").mockImplementation((_s, p = PRIORITY.visible) => (asked.push(p), new Promise<void>(() => {})));
  return { asked, level: (i: number) => (typeof asked[i] === "function" ? (asked[i] as () => number)() : asked[i]), restore: () => take.mockRestore() };
}

afterEach(() => setPrefs({ animeSeparateEntries: false }));

test("grouped seasons use franchise art & logo (base has no label, later has tab label); separate keeps own art (#325)", async () => {
  expect(await banners([s1])).toEqual([{ name: "Lantern Coast", ...general, logos: [general.logo], label: undefined }]);
  expect(await banners([s2])).toEqual([{ name: "Lantern Coast", ...general, logos: [general.logo], label: "Season 2" }]);
  setPrefs({ animeSeparateEntries: true });
  expect(await banners([s1, s2])).toEqual([null, null]);
});

test("an airing show nothing links yet takes its art from the title it plays from, as its page does (#371)", async () => {
  const airing = entry(920003, "Harbor Lights", 2026);
  const plays = "tt0000930";
  const zipLogo = "https://art.example/anizip/920003/logo.png";
  const art = { background: "https://art.example/background/tt0000930.jpg", logo: "https://art.example/cover/tt0000930.jpg" };
  const qc = client();
  qc.setQueryData(keys.anime.media(airing.id), { ...airing, relations: { edges: [] } } as unknown as Anime);
  qc.setQueryData(keys.anime.seasons(airing.id), { seasons: [{ card: airing, label: "Season 1" }], order: [airing], complete: true });
  qc.setQueryData(keys.anime.listedImdb(airing.id), null);
  qc.setQueryData(keys.aniZip(airing.id), { mappings: { imdb_id: plays }, episodes: {}, images: [{ coverType: "Fanart", url: "https://art.example/anizip/920003/fanart.jpg" }, { coverType: "Clearlogo", url: zipLogo }] });
  qc.setQueryData(keys.anime.imdb(airing.id), { id: plays, by: "mapping" });
  qc.setQueryData(keys.meta("series", plays), { id: plays, type: "series", name: "Harbor Lights", ...art });
  expect(await banners([airing], qc)).toEqual([{ name: "Harbor Lights", ...art, logos: [art.logo, zipLogo], label: undefined }]);
});

test("#380: each slide's art comes on its own; first slide goes ahead of shelves, others with them", async () => {
  const held = holdAniList();
  try {
    expect(await banners([s1, entry(920004, "Quiet Orchard", 2024)])).toEqual([{ name: "Lantern Coast", ...general, logos: [general.logo], label: undefined }, undefined]);
    held.asked.length = 0;
    await banners([entry(920005, "Paper Comet", 2025), entry(920006, "Iron Meadow", 2025)], client(), PRIORITY.visible, PRIORITY.page);
    expect(held.asked.map((_, i) => held.level(i))).toEqual([PRIORITY.page, PRIORITY.visible]);
  } finally {
    held.restore();
  }
  const clock = { t: 0, now: () => clock.t, sleep: async (ms: number) => void (clock.t += ms) };
  const queue = new Limiter({ burst: 1, perMinute: 60, retries: 1, defaultWait: 1000, maxWait: 1000 }, clock);
  await queue.take();
  const order: string[] = [];
  await Promise.all([
    queue.take(undefined, rowPriority("in")).then(() => order.push("shelf")),
    queue.take(undefined, held.asked[0]).then(() => order.push("slide 1")),
    queue.take(undefined, held.asked[1]).then(() => order.push("slide 2")),
  ]);
  expect(order).toEqual(["slide 1", "shelf", "slide 2"]);
});

test("#380: the carousel shows the leading slides whose art is known, in order", () => {
  const art: BannerArt = { name: "Lantern Coast", ...general };
  expect(slidesReady([])).toBe(0);
  expect(slidesReady([undefined, art, art])).toBe(0);
  expect(slidesReady([art, undefined, art])).toBe(1);
  expect(slidesReady([art, null, art])).toBe(3);
});
