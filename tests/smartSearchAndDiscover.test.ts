import "./storageStub";
import { beforeEach, describe, expect, test } from "bun:test";
import {
  appendQueryToken,
  applyHydration,
  foldSearchTitle,
  formatHitReasons,
  formatHitSubtitle,
  hasWrappingQuotes,
  isTitleOrFranchiseSmartHit,
  quickRefinersFor,
  smartHitToAnimeItem,
  stripWrappingQuotes,
  titleMatchTier,
  viewingLimitToCertMax,
} from "../src/lib/catalog/smartSearch";
import { buildTasteProfile, impressionPenalty, loadImpressions, pickForMe, recordImpressions, scoreCandidate, serendipityScore } from "../src/lib/catalog/taste";
import type { MetaPreview, Progress, SmartHit, SmartSignal } from "../src/lib/types";

const NOW = Date.UTC(2026, 10, 22), DAY = 86_400_000;
const preview = (overrides: Partial<MetaPreview> & { id: string }): MetaPreview => ({ type: "movie", name: overrides.id, ...overrides });

const hit = (overrides: Partial<SmartHit> = {}): SmartHit => ({
  id: "tt0000001",
  tmdbId: 100,
  anilistId: null,
  title: "Sample Film",
  mediaType: "movie",
  isMovie: true,
  year: 2003,
  runtime: 120,
  country: "KR",
  genres: ["Thriller", "Drama"],
  acclaim: 0.85,
  notability: 0.8,
  certBucket: 4,
  score: 0.92,
  exactTitle: false,
  matchReasons: ["Slow burn", "Korean"],
  whyTags: ["Revenge", "Slow burn"],
  ...overrides,
});

describe("Smart Search v2 Helpers (Rust-authoritative signals & hydration)", () => {
  test("maps profile viewing limits to PSRC v2 cert_bucket ceilings", () => {
    expect(viewingLimitToCertMax(null)).toBeUndefined();
    expect(viewingLimitToCertMax(6)).toBe(1);
    expect(viewingLimitToCertMax(9)).toBe(2);
    expect(viewingLimitToCertMax(12)).toBe(2);
    expect(viewingLimitToCertMax(14)).toBe(3);
    expect(viewingLimitToCertMax(16)).toBe(3);
    expect(viewingLimitToCertMax(17)).toBe(4);
    expect(viewingLimitToCertMax(18)).toBe(5);
  });

  test("applies Phase B hydration strictly in-place without dropping Phase A fallbacks", () => {
    const base = preview({ id: "tt0000001", name: "Sample", poster: "https://media.example.com/fallback.jpg" });
    const upgraded = applyHydration(base, {
      id: "tt0000001",
      poster: "https://media.example.com/tmdb.jpg",
      imdbRating: "8.4",
      certification: "R",
    });
    expect(upgraded.poster).toBe("https://media.example.com/tmdb.jpg");
    expect(upgraded.imdbRating).toBe("8.4");
    expect(upgraded.certification).toBe("R");
    expect(applyHydration(base, { id: "tt0000001", poster: null }).poster).toBe("https://media.example.com/fallback.jpg");
  });

  test("formats semantic card subtitles and deduplicated match reasons", () => {
    const h = hit();
    expect(formatHitSubtitle(h)).toBe("2003 · 120m");
    expect(formatHitSubtitle(h, { id: h.id, imdbRating: "8.4", runtime: 120 })).toBe("2003 · 120m · ★ 8.4");
    expect(formatHitReasons(h, 2)).toEqual(["Slow burn", "Korean"]);
    expect(formatHitReasons(h, 3)).toEqual(["Slow burn", "Korean", "Revenge"]);
  });

  test("converts anime films with isMovie=true into MOVIE format AnimeItems", () => {
    const animeFilm = hit({ id: "tt0000009", mediaType: "anime", isMovie: true, anilistId: 199 });
    const item = smartHitToAnimeItem({ preview: preview({ id: "tt0000009", type: "movie", name: "Spirit Film" }), hit: animeFilm });
    expect(item.type).toBe("movie");
    expect(item.format).toBe("MOVIE");
    expect(item.anilistId).toBe(199);
  });

  test("quickRefinersFor hides already-active signals and respects allowAnime", () => {
    const active: SmartSignal[] = [
      { id: "runtime:100", kind: "runtime", label: "Under 100m", removable: true, hardFilter: true },
      { id: "exclude:scary", kind: "exclude", label: "Not scary", removable: true, hardFilter: false },
    ];
    const refs = quickRefinersFor(active, false);
    expect(refs.some((r) => r.id === "ref:under100")).toBe(false);
    expect(refs.some((r) => r.id === "ref:notscary")).toBe(false);
    expect(refs.some((r) => r.id === "ref:anime")).toBe(false);
    expect(appendQueryToken("cozy thriller", "under 100m")).toBe("cozy thriller under 100m");
    expect(appendQueryToken("cozy under 100m", "under 100m")).toBe("cozy under 100m");
  });

  test("ranks exact, franchise prefix, phrase/all-token, and non-lexical title tiers cleanly", () => {
    expect(hasWrappingQuotes('"Dune"')).toBe(true);
    expect(hasWrappingQuotes("'Dark'")).toBe(true);
    expect(hasWrappingQuotes("Dune")).toBe(false);
    expect(stripWrappingQuotes('"Dune"')).toBe("Dune");
    expect(foldSearchTitle("South Park: Bigger, Longer & Uncut")).toBe("south park bigger longer and uncut");

    // Tier 0: exact matches (incl. leading "the ", numeral equivalence 2 <-> two / ii, pt <-> part)
    expect(titleMatchTier("Dune", "dune")).toBe(0);
    expect(titleMatchTier("The French Dispatch", "french dispatch")).toBe(0);
    expect(titleMatchTier("Dune: Part Two", "dune part 2")).toBe(0);
    expect(titleMatchTier("Dune: Part II", "dune pt 2")).toBe(0);
    expect(titleMatchTier("South Park", "south park")).toBe(0);

    // Tier 1: word-boundary prefix / franchise subtitles
    expect(titleMatchTier("Dune: Part Two", "dune")).toBe(1);
    expect(titleMatchTier("Dune: Prophecy", "dune")).toBe(1);
    expect(titleMatchTier("South Park: Bigger, Longer & Uncut", "south park")).toBe(1);
    expect(titleMatchTier("Inside Out 2", "inside out")).toBe(1);

    // Tier 2: whole-phrase / all-token matches
    expect(titleMatchTier("Frank Herbert's Dune", "dune")).toBe(2);
    expect(titleMatchTier("Children of Dune", "dune")).toBe(2);
    expect(titleMatchTier("El Camino: A Breaking Bad Movie", "breaking bad")).toBe(2);

    // Tier 3: unrelated / semantic neighbors must NEVER qualify as title/franchise hits
    expect(titleMatchTier("Blade Runner 2049", "dune")).toBe(3);
    expect(titleMatchTier("Arrival", "dune")).toBe(3);
    expect(titleMatchTier("Family Guy", "south park")).toBe(3);

    expect(isTitleOrFranchiseSmartHit(hit({ title: "Dune", exactTitle: true, matchReasons: ["Exact title"] }), "dune")).toBe(true);
    expect(isTitleOrFranchiseSmartHit(hit({ title: "Dune: Part Two", exactTitle: false, matchReasons: ["Same franchise"] }), "dune")).toBe(true);
    expect(isTitleOrFranchiseSmartHit(hit({ title: "Blade Runner 2049", exactTitle: false, matchReasons: ["Similar vibe"] }), "dune")).toBe(false);
    expect(isTitleOrFranchiseSmartHit(hit({ title: "Arrival", exactTitle: false, matchReasons: ["Similar"] }), "dune")).toBe(false);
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
