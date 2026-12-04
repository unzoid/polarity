import "./storageStub";
import { beforeEach, describe, expect, test } from "bun:test";
import { applySmartFilters, looksLikeTitle, parseSmartQuery } from "../src/lib/catalog/smartSearch";
import { buildTasteProfile, impressionPenalty, loadImpressions, pickForMe, recordImpressions, scoreCandidate, serendipityScore } from "../src/lib/catalog/taste";
import type { MetaPreview, Progress } from "../src/lib/types";

const NOW = Date.UTC(2026, 10, 22), DAY = 86_400_000;
const preview = (overrides: Partial<MetaPreview> & { id: string }): MetaPreview => ({ type: "movie", name: overrides.id, ...overrides });

describe("Zero-LLM Smart Search AST & Chips (#618)", () => {
  test("distinguishes real titles from genres, decades, and filter queries", () => {
    const scary = [preview({ id: "tt0000001", name: "Scary Movie" }), preview({ id: "tt0000002", name: "Scary Stories" })];
    expect(parseSmartQuery("scary movie").chips.length).toBeGreaterThan(0);
    expect(looksLikeTitle("scary movie", scary)).toBe(true);
    expect(looksLikeTitle("American Horror Story", [preview({ id: "tt0000003", type: "series", name: "American Horror Story" })])).toBe(true);
    expect(looksLikeTitle("90s romcom movies 8+", [preview({ id: "tt0000004", name: "Romantic Comedy" })])).toBe(false);
    expect(looksLikeTitle("horror movies", undefined)).toBe(false);

    for (const [q, g] of [["crime", "Crime"], ["comedy", "Comedy"], ["mystery", "Mystery"], ["adventure", "Adventure"], ["western", "Western"], ["horror", "Horror"]]) {
      expect(parseSmartQuery(q)).toMatchObject({ genres: [g], textQuery: "" });
    }
    expect(looksLikeTitle("crime", [preview({ id: "tt0000008", name: "Crime Scene" })])).toBe(false);

    for (const q of ["90's", "'90s", "’90s", "1990's", "90s"]) expect(parseSmartQuery(q).yearRange).toEqual([1990, 1999]);
    expect(parseSmartQuery("90's").textQuery).toBe("");
    expect(looksLikeTitle("90's", [preview({ id: "tt0000007", type: "series", name: "That '90s Show" })])).toBe(false);
  });

  test("parses chips, negated genres, paired TMDB show genres, and dismissed-chip filtering", () => {
    const parsed = parseSmartQuery("90s romcom movies 8+");
    expect(parsed).toMatchObject({ yearRange: [1990, 1999], genres: ["Romance", "Comedy"], mediaType: "movie", minRating: 8, textQuery: "" });
    expect(parsed.chips.map((c) => c.id)).toEqual(["decade:1990", "rating:8", "type:movie", "genre:romance", "genre:comedy"]);
    expect(parseSmartQuery("short scifi under 95m space")).toMatchObject({ maxRuntimeMins: 95, genres: ["Sci-Fi"], textQuery: "short space" });

    const notScary = parseSmartQuery("christmas movie not scary");
    expect([notScary.genres, notScary.chips.map((c) => c.id)]).toEqual([[], ["type:movie"]]);
    const noAction = parseSmartQuery("cozy anime without action");
    expect([noAction.genres, noAction.chips.map((c) => c.id)]).toEqual([[], ["type:anime"]]);

    const show = preview({ id: "tt0000005", type: "series", name: "Orbit", genres: ["Fantasy", "Drama"] });
    const film = preview({ id: "tt0000006", type: "movie", name: "Orbit", genres: ["Fantasy"] });
    expect(applySmartFilters([show], parseSmartQuery("scifi shows"))).toEqual([show]);
    expect(applySmartFilters([film], parseSmartQuery("scifi movies"))).toEqual([]);

    const p90 = parseSmartQuery("90s scifi 8+");
    const items = [
      preview({ id: "tt0000001", genres: ["Sci-Fi"], releaseInfo: "1999", imdbRating: "8.7" }),
      preview({ id: "tt0000002", genres: ["Sci-Fi"], releaseInfo: "2022", imdbRating: "8.4" }),
      preview({ id: "tt0000003", genres: ["Sci-Fi"], releaseInfo: "1995", imdbRating: "6.5" }),
    ];
    expect(applySmartFilters(items, p90)?.map((m) => m.id)).toEqual(["tt0000001"]);
    expect(applySmartFilters(items, p90, new Set(["decade:1990"]))?.map((m) => m.id)).toEqual(["tt0000001", "tt0000002"]);
  });
});

describe("Upgraded taste.ts: decay, binge compression, SessionIntent & impressions", () => {
  beforeEach(() => localStorage.removeItem("polar.taste.impressions"));

  test("wall-clock decay, stale abandonment downweight, and logarithmic binge compression", () => {
    const history: Progress[] = [
      ...Array.from({ length: 30 }, (_, i) => ({ metaId: "tt0000200", videoId: `tt0000200:1:${i + 1}`, type: "series" as const, name: "Long Comedy", position: 1300, duration: 1400, updatedAt: NOW - DAY })),
      ...[1, 2, 3].map((d) => ({ metaId: `tt000020${d}`, videoId: `tt000020${d}`, type: "movie" as const, name: `SciFi ${d}`, position: 5300, duration: 5400, updatedAt: NOW - d * DAY })),
      { metaId: "tt0000204", videoId: "tt0000204", type: "movie", name: "Abandoned Horror", position: 180, duration: 5400, updatedAt: NOW - 30 * DAY },
    ];
    const genreMap: Record<string, string[]> = { tt0000200: ["Comedy"], tt0000201: ["Sci-Fi"], tt0000202: ["Sci-Fi"], tt0000203: ["Sci-Fi"], tt0000204: ["Horror"] };
    const taste = buildTasteProfile({ history, library: [], genresOf: (id) => genreMap[id], now: NOW });
    expect(taste.genres.get("sci-fi")!).toBeGreaterThan(taste.genres.get("comedy")!);
    expect(taste.genres.get("horror")!).toBeLessThan(0.05);
    expect(taste.confidence).toBeCloseTo(5 / 10, 5);
  });

  test("SessionIntent boosts matching picks and passive impressions fatigue ignored titles", () => {
    const a = preview({ id: "tt0000301", type: "movie", genres: ["Drama"], releaseInfo: "2020", imdbRating: "8.0" });
    const b = preview({ id: "tt0000302", type: "movie", genres: ["Sci-Fi"], releaseInfo: "1997", imdbRating: "8.0" });
    const session = { genre: "Sci-Fi", era: [1990, 1999] as [number, number] };
    expect(scoreCandidate(b, undefined, session)).toBeGreaterThan(scoreCandidate(a, undefined, session));
    recordImpressions(Array(5).fill("tt0000302"), NOW);
    const imps = loadImpressions();
    expect(impressionPenalty("tt0000302", imps, NOW)).toBeGreaterThan(0.2);
    expect(pickForMe([a, b], new Set(), undefined, () => 0, { impressions: imps, now: NOW })?.id).toBe("tt0000301");
    expect([serendipityScore(b, [["Drama", "Romance"]]), serendipityScore(a, [["Drama"]])]).toEqual([1, 0]);
  });
});
