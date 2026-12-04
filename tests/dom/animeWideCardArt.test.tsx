import { afterEach, expect, test } from "bun:test";
import { useAnimePageArt, type Anime, type AnimeCard as Media, type PageArt, type SeasonWalk } from "../../src/lib/anime";
import { keys } from "../../src/lib/net";
import { setPrefs } from "../../src/lib/settings/prefs";
import { animeEntry, makeQueryClient, renderWithQuery } from "./helpers";
import { tick } from "./render";

const entry = (id: number, name: string, year: number, format = "TV") => animeEntry(id, name, { format, startDate: { year, month: 1, day: 1 } });
const s1 = entry(930001, "Harbour Lights", 2016);
const s2 = entry(930002, "Harbour Lights Season 2", 2018);
const film = entry(930003, "Harbour Lights: The Last Ferry", 2020, "MOVIE");
const alone = entry(930004, "Paper Orchard", 2021, "MOVIE");
const [series, filmId, aloneId] = ["tt0000930", "tt0000931", "tt0000934"];
const art = (id: string) => ({ background: `https://art.example/background/${id}.jpg`, logo: `https://art.example/logo/${id}.png` });
const edge = (relationType: string, to: Media) => ({ relationType, node: { id: to.id, type: "ANIME", format: to.format, episodes: 12 } });
const relations: Record<number, ReturnType<typeof edge>[]> = {
  [s1.id]: [edge("SEQUEL", s2)],
  [s2.id]: [edge("PREQUEL", s1), edge("SEQUEL", film)],
  [film.id]: [edge("PREQUEL", s2)],
  [alone.id]: [],
};
const walk: SeasonWalk = { seasons: [{ card: s1, label: "Season 1" }, { card: s2, label: "Season 2" }, { card: film, label: "Movie" }], order: [s1, s2, film], complete: true };
const zip = (season: number) => ({
  mappings: {},
  episodes: { "1": { episode: "1", seasonNumber: season } },
  images: [{ coverType: "Fanart", url: "https://art.example/fanart/930.jpg" }, { coverType: "Clearlogo", url: "https://art.example/clearlogo/930.png" }],
});

function client() {
  const qc = makeQueryClient([
    [keys.animeLinks, []],
    [keys.meta("series", series), { id: series, type: "series", name: "Harbour Lights", ...art(series) }],
    [keys.meta("movie", filmId), { id: filmId, type: "movie", name: "Harbour Lights: The Last Ferry", ...art(filmId) }],
    [keys.meta("movie", aloneId), { id: aloneId, type: "movie", name: "Paper Orchard", ...art(aloneId) }],
  ]);
  for (const [e, imdb, z] of [[s1, series, zip(1)], [s2, series, zip(2)], [film, filmId, zip(0)]] as const) {
    qc.setQueryData(keys.anime.media(e.id), { ...e, relations: { edges: relations[e.id] } } as unknown as Anime);
    qc.setQueryData(keys.anime.seasons(e.id), walk);
    qc.setQueryData(keys.anime.listedImdb(e.id), imdb);
    qc.setQueryData(keys.anime.imdb(e.id), { id: imdb });
    qc.setQueryData(keys.aniZip(e.id), z);
  }
  qc.setQueryData(keys.anime.media(alone.id), { ...alone, relations: { edges: [] } } as unknown as Anime);
  qc.setQueryData(keys.anime.seasons(alone.id), { seasons: [{ card: alone, label: "Movie" }], order: [alone], complete: true });
  qc.setQueryData(keys.anime.listedImdb(alone.id), aloneId);
  qc.setQueryData(keys.anime.imdb(alone.id), { id: aloneId });
  qc.setQueryData(keys.aniZip(alone.id), { mappings: {}, episodes: {}, images: [] });
  return qc;
}

async function pageArt(card: Media, enabled = true) {
  let out: PageArt | null | undefined;
  function Probe() {
    out = useAnimePageArt(card, enabled);
    return null;
  }
  const { unmount } = await renderWithQuery(<Probe />, { qc: client() });
  await tick(20);
  await unmount();
  return out;
}

const franchise = { ...art(series), logos: [art(series).logo, "https://art.example/clearlogo/930.png"] };
afterEach(() => setPrefs({ animeSeparateEntries: false }));

test("grouped vs separate wide card art for franchise seasons, films, standalone and off-screen (#336)", async () => {
  expect(await pageArt(s2)).toEqual(franchise);
  expect(await pageArt(s1)).toEqual(franchise);
  expect(await pageArt(film)).toEqual(franchise);
  expect(await pageArt(alone)).toEqual({ ...art(aloneId), logos: [art(aloneId).logo] });
  expect(await pageArt(s2, false)).toBeUndefined();

  setPrefs({ animeSeparateEntries: true });
  expect(await pageArt(alone)).toEqual({ ...art(aloneId), logos: [art(aloneId).logo] });
  expect(await pageArt(s2)).toEqual({ background: s2.bannerImage!, logo: undefined, logos: [] });
  expect(await pageArt(film)).toEqual({ background: film.bannerImage!, logo: undefined, logos: [] });
  expect(await pageArt(s1)).toEqual(franchise);
});
