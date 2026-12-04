import { describe, expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";
import { titlePage, type PageLookup } from "../src/lib/anime/titlePage";
import type { AnimeLink } from "../src/lib/library/identity";
import type { MetaPreview } from "../src/lib/types";

function lookup(over: Partial<PageLookup> = {}): PageLookup & { asked: string[] } {
  const asked: string[] = [];
  return {
    asked, animeEnabled: true, links: async () => [],
    meta: async (type, id) => (asked.push(`meta ${id}`), { id, type, name: "Show", genres: ["Animation"], releaseInfo: "2020" }),
    anilistForImdb: async (id) => (asked.push(`anilist ${id}`), id === "tt1" ? 101 : null),
    anilistForKitsu: async (k) => (asked.push(`kitsu ${k}`), k === 7 ? 707 : null),
    storage: memoryStorage(), now: () => 1_000_000, ...over,
  };
}
const link = (canonical: string, anilist: number, updatedAt = 1): AnimeLink => ({ canonical, anilist, updatedAt });
const preview = (genres: string[]): MetaPreview => ({ id: "tt1", type: "series", name: "Show", genres });

describe("titlePage routing", () => {
  test("resolves IMDb/Kitsu/stored links, skips non-animated or disabled anime, caches & recovers from failure", async () => {
    expect(await titlePage("series", "tt1", undefined, lookup())).toEqual({ kind: "anime", anilist: 101 });
    const nonAnim = lookup();
    expect([await titlePage("movie", "tt2", preview(["Drama"]), nonAnim), nonAnim.asked]).toEqual([{ kind: "title" }, []]);

    const stored = lookup({ links: async () => [link("tt9", 50, 2), link("tt9", 40, 3), link("tt8", 30)] });
    expect([await titlePage("series", "tt9", undefined, stored), stored.asked]).toEqual([{ kind: "anime", anilist: 40 }, []]);

    expect(await titlePage("series", "kitsu:7", undefined, lookup())).toEqual({ kind: "anime", anilist: 707 });
    const kitsuLinked = lookup({ links: async () => [{ ...link("kitsu:5", 55), kitsu: 5 }] });
    expect([await titlePage("series", "kitsu:5", undefined, kitsuLinked), kitsuLinked.asked]).toEqual([{ kind: "anime", anilist: 55 }, []]);

    const storage = memoryStorage();
    const first = lookup({ storage });
    await titlePage("series", "tt1", undefined, first);
    await titlePage("series", "tt3", undefined, first);
    const again = lookup({ storage });
    expect([await titlePage("series", "tt1", undefined, again), await titlePage("series", "tt3", undefined, again), again.asked]).toEqual([{ kind: "anime", anilist: 101 }, { kind: "title" }, []]);
    const later = lookup({ storage, now: () => 1_000_000 + 8 * 86_400_000 });
    await titlePage("series", "tt3", undefined, later);
    expect(later.asked).toEqual(["meta tt3", "anilist tt3"]);

    const failStore = memoryStorage();
    expect(await titlePage("series", "tt1", undefined, lookup({ storage: failStore, anilistForImdb: async () => { throw new Error("offline"); } }))).toEqual({ kind: "title" });
    expect(await titlePage("series", "tt1", undefined, lookup({ storage: failStore }))).toEqual({ kind: "anime", anilist: 101 });

    const off = lookup({ animeEnabled: false });
    expect([await titlePage("series", "tt1", undefined, off), await titlePage("series", "kitsu:7", undefined, off)]).toEqual([{ kind: "title" }, { kind: "title" }]);
  });
});
