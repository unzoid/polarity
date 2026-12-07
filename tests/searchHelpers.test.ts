import "./storageStub";
import { describe, expect, test } from "bun:test";
import { filterEpisodes } from "../src/desk/EpisodeTools";
import { genreOf } from "../src/lib/catalog/genres";
import { searchMinLength } from "../src/lib/catalog/searchQuery";
import { searchRows } from "../src/lib/catalog/searchRows";
import { PAGE_IDS, PAGE_LABELS, PAGE_SECTIONS } from "../src/lib/settings/pages";
import { SETTINGS } from "../src/lib/settings/schema";
import { searchSettings } from "../src/lib/settings/searchIndex";
import type { Video } from "../src/lib/types";

describe("search helpers", () => {
  test("searchMinLength & searchRows ordering (#338)", () => {
    expect(["q", "qu", "夜", "あ", "한", "ح"].map(searchMinLength)).toEqual([2, 2, 1, 1, 1, 2]);
    const rowsFor = (q: string, animeGenre: boolean) => searchRows(genreOf(q), animeGenre);
    for (const q of ["Slice of Life", "isekai", "Mecha"]) expect(rowsFor(q, true)).toEqual(["anime", "movies", "series"]);
    expect(rowsFor("Action", true)).toEqual(["movieGenre", "seriesGenre", "anime", "movies", "series"]);
    expect(rowsFor("horror", true)).toEqual(["movieGenre", "anime", "movies", "series"]);
    expect(rowsFor("Western", false)).toEqual(["movieGenre", "seriesGenre", "movies", "series", "anime"]);
    expect(rowsFor("glass orchard", false)).toEqual(["movies", "series", "anime"]);
    // Short & tricky titles (2-char "Up", vibe/genre/country-adjacent titles) stay title rows, never genre rows.
    for (const q of ["Up", "Her", "Dune", "South Park", "Dark", "Oldboy", "True Detective", "The French Dispatch"]) {
      expect(q.length >= searchMinLength(q)).toBe(true);
      expect(genreOf(q)).toBeUndefined();
      expect(rowsFor(q, false)).toEqual(["movies", "series", "anime"]);
    }
  });

  test("filterEpisodes matches blank, numbers, prefixes, text, and custom display numbers", () => {
    const eps: Video[] = [
      { id: "tt1:1:1", season: 1, episode: 1, title: "Romance Dawn", overview: "Luffy sets sail." },
      { id: "tt1:1:42", season: 1, episode: 42, title: "Bursting Out", overview: "Arlong Park battle." },
      { id: "tt1:1:483", season: 1, episode: 483, title: "Looking for the Answer", overview: "Marineford climax." },
      { id: "tt1:2:1015", season: 2, episode: 1015, title: "Straw Hat Luffy", overview: "Rooftop arrival on Onigashima." },
    ];
    expect(filterEpisodes(eps, "   ")).toHaveLength(4);
    expect([["483", [483]], ["ep 42", [42]], ["#1015", [1015]], ["s2e1015", [1015]], ["s1e1015", []], ["romance", [1]], ["onigashima", [1015]]]
      .map(([q]) => filterEpisodes(eps, q as string).map((e) => e.episode)))
      .toEqual([[483], [42], [1015], [1015], [], [1], [1015]]);
    const custom = new Map<string, number>([["tt1:1:42", 99]]);
    expect(filterEpisodes(eps, "99", (v) => custom.get(v.id) ?? v.episode).map((e) => e.id)).toEqual(["tt1:1:42"]);
  });

  test("searchSettings finds AniList/MAL services and every sectioned page covers all its settings (#84)", () => {
    const search = (q: string) => searchSettings(q, (id) => PAGE_LABELS[id], new Set(PAGE_IDS)).map((e) => `${e.page}:${e.id}`);
    expect(search("anilist")[0]).toBe("services:anilist");
    expect(search("import")).toContain("services:anilist");
    expect(search("sign in")).toContain("services:anilist");
    expect(search("myanimelist")[0]).toBe("services:mal");
    expect(search("mal")).toContain("services:mal");
    expect(search("import")).toContain("services:mal");

    const above = new Set(["animeEnabled"]);
    for (const [page, sections] of Object.entries(PAGE_SECTIONS)) {
      const ids = sections!.flatMap((s) => s.settings);
      expect(new Set(ids).size).toBe(ids.length);
      expect(ids.slice().sort()).toEqual(SETTINGS.filter((s) => s.page === page && !above.has(s.id)).map((s) => s.id).sort());
    }
  });
});
