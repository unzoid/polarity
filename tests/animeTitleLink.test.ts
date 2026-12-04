import "./storageStub";
import { describe, expect, test } from "bun:test";
import { animeImdb, lookupTitles, type Titled, type Links, type Lookup } from "../src/lib/anime/search";
import type { AniZip } from "../src/lib/anime/anizip";
import type { MetaPreview, SearchResults, Video } from "../src/lib/types";

const DAY = 86_400_000;
const premiere = Date.now() - 15 * DAY - DAY / 2;
const year = new Date(premiere).getUTCFullYear();
const show: Titled = {
  id: 9001, format: "TV", seasonYear: year,
  title: { romaji: "Hoshikuzu Ryokou-dan", english: null, native: "星屑旅行団" },
  synonyms: ["Stardust Wanderers"],
} as unknown as Titled;

const aired = (n: number) => new Date(premiere + (n - 1) * 7 * DAY).toISOString();
const zipWithEpisodes = (mappings: AniZip["mappings"] = { anilist_id: 9001 }): AniZip => ({
  mappings,
  episodes: Object.fromEntries([1, 2, 3].map((n) => [String(n), { episode: String(n), seasonNumber: 1, episodeNumber: n, airDateUtc: aired(n) }])),
});
const series = (id: string, name: string, releaseInfo = `${year}-`): MetaPreview => ({ id, type: "series", name, releaseInfo }) as MetaPreview;
const dated = (id: string): Video[] => [1, 2, 3].map((n) => ({ id: `${id}:1:${n}`, title: "", season: 1, episode: n, released: aired(n).slice(0, 10) }));
const none: Links = { listed: async () => null, stored: async () => undefined };

function catalog(found: Record<string, MetaPreview[]>, episodes: Record<string, Video[]> = {}, failing: string[] = []) {
  const searched: string[] = [];
  const lookup: Lookup = {
    search: async (q): Promise<SearchResults> => {
      searched.push(q);
      if (failing.includes(q) || failing.includes("*")) throw new Error("offline");
      return { movies: [], series: found[q] ?? [] };
    },
    meta: async (_t, id) => ({ id, type: "series", name: "", videos: episodes[id] ?? [] }) as never,
  };
  return { lookup, searched };
}

describe("linking an anime no mapping knows (#189, #394)", () => {
  test("matches by English synonym, undated name+year, null ani.zip, romaji query, and tolerates partial search failure", async () => {
    const sw = { "Stardust Wanderers": [series("tt0000901", "Stardust Wanderers")] };
    expect(await animeImdb(show, zipWithEpisodes(), catalog(sw, { tt0000901: dated("tt0000901") }).lookup, none)).toEqual({ id: "tt0000901", by: "title" });
    expect(await animeImdb(show, zipWithEpisodes(), catalog(sw).lookup, none)).toEqual({ id: "tt0000901", by: "title" });
    expect(await animeImdb(show, null, catalog(sw).lookup, none)).toEqual({ id: "tt0000901", by: "title" });
    expect(await animeImdb(show, null, catalog({ "Hoshikuzu Ryokou-dan": [series("tt0000901", "Stardust Wanderers")] }).lookup, none)).toEqual({ id: "tt0000901", by: "title" });
    expect(await animeImdb(show, null, catalog(sw, {}, ["Hoshikuzu Ryokou-dan"]).lookup, none)).toEqual({ id: "tt0000901", by: "title" });
    await expect(animeImdb(show, null, catalog({}, {}, ["*"]).lookup, none)).rejects.toThrow("offline");
  });

  test("rejects wrong years, substring titles, and respects mapping > stored > kitsu precedence", async () => {
    expect(await animeImdb(show, zipWithEpisodes(), catalog({ "Stardust Wanderers": [series("tt0000902", "Stardust Wanderers", "1998-1999")] }, { tt0000902: [{ id: "tt0000902:1:1", title: "", season: 1, episode: 1, released: "1998-04-01" }] }).lookup, none)).toBeNull();
    expect(await animeImdb(show, zipWithEpisodes(), catalog({ "Stardust Wanderers": [series("tt0000902", "Stardust Wanderers", "2003-2004")] }).lookup, none)).toBeNull();
    expect(await animeImdb(show, null, catalog({ "Stardust Wanderers": [series("tt0000903", "Stardust Wanderers: The Musical")] }).lookup, none)).toBeNull();

    const listed = catalog({});
    expect(await animeImdb(show, null, listed.lookup, { listed: async () => "tt0000904", stored: async () => undefined })).toEqual({ id: "tt0000904", by: "mapping" });
    expect(listed.searched).toEqual([]);

    const sw = { "Stardust Wanderers": [series("tt0000901", "Stardust Wanderers")] };
    const stored = catalog(sw);
    expect(await animeImdb(show, null, stored.lookup, { listed: async () => null, stored: async () => "tt0000905" })).toEqual({ id: "tt0000905", by: "stored" });
    expect(stored.searched).toEqual([]);
    expect(await animeImdb(show, { mappings: { anilist_id: 9001, imdb_id: "tt0000906" }, episodes: {} }, catalog({}).lookup, { listed: async () => null, stored: async () => "tt0000905" })).toEqual({ id: "tt0000906", by: "mapping" });

    const kitsuOnly = catalog(sw);
    expect(await animeImdb(show, { mappings: { anilist_id: 9001, kitsu_id: 77 }, episodes: {} }, kitsuOnly.lookup, none)).toBeNull();
    expect(kitsuOnly.searched).toEqual([]);
  });

  test("lookupTitles ordering and disambiguating same-name series by Animation genre or nearer year", async () => {
    expect(lookupTitles({
      title: { romaji: "Hoshikuzu Ryokou-dan 2nd Season", english: "Stardust Wanderers Season 2", native: "星屑旅行団 第2期" },
      synonyms: ["Stardust Wanderers season 2", "SW2"],
    })).toEqual(["Stardust Wanderers Season 2", "Hoshikuzu Ryokou-dan 2nd Season", "Stardust Wanderers", "Hoshikuzu Ryokou-dan", "SW2", "星屑旅行団 第2期"]);

    const live = { ...series("tt0000911", "Stardust Wanderers"), genres: ["Adventure", "Drama"] };
    const animated = { ...series("tt0000912", "Stardust Wanderers"), genres: ["Animation", "Adventure"] };
    expect(await animeImdb(show, zipWithEpisodes(), catalog({ "Stardust Wanderers": [live, animated] }).lookup, none)).toEqual({ id: "tt0000912", by: "title" });
    expect(await animeImdb(show, zipWithEpisodes(), catalog({ "Stardust Wanderers": [series("tt0000913", "Stardust Wanderers", `${year + 1}-`), series("tt0000914", "Stardust Wanderers")] }).lookup, none)).toEqual({ id: "tt0000914", by: "title" });
  });
});
