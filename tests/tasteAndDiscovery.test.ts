import "./storageStub";
import { afterEach, describe, expect, setSystemTime, test } from "bun:test";
import { filmography } from "../src/lib/catalog/people";
import { todaysShelves } from "../src/lib/catalog/shelves";
import { buildTasteProfile, pickForMe } from "../src/lib/catalog/taste";
import type { LibraryItem, MetaPreview, Progress } from "../src/lib/types";

const movie = (id: string, name: string, genres: string[], imdbRating = "7.8"): MetaPreview => ({
  id, type: "movie", name, genres, imdbRating,
  poster: `https://images.example.com/${id}.jpg`, background: `https://images.example.com/${id}-bg.jpg`,
});
const watched = (metaId: string, type: "movie" | "series", updatedAt: number): Progress => ({
  metaId, type, videoId: metaId, name: `Title ${metaId}`, position: 7000, duration: 7200, updatedAt,
});
const saved = (id: string, type: "movie" | "series", addedAt: number): LibraryItem => ({ id, type, name: `Saved ${id}`, addedAt });

describe("Tier 2: Taste engine & honest personalization", () => {
  // todaysShelves mixes a per-day noise into the genre order; pin the day so the taste-led order is what's checked.
  afterEach(() => setSystemTime());
  test("buildTasteProfile, todaysShelves, pickForMe, and writer filmography", () => {
    setSystemTime(new Date("2026-12-01T12:00:00Z"));
    const g1 = new Map([["tt0000001", ["Sci-Fi", "Thriller"]], ["tt0000002", ["Sci-Fi", "Mystery"]], ["tt0000003", ["Comedy"]], ["tt0000004", ["Horror"]], ["tt0000005", ["Horror"]]]);
    const t1 = buildTasteProfile({ history: [watched("tt0000001", "movie", 2000), watched("tt0000002", "movie", 1900)], library: [saved("tt0000003", "series", 1800)], hidden: new Set(["tt0000004", "tt0000005"]), genresOf: (id) => g1.get(id) });
    expect(t1.sampleSize).toBe(5);
    expect(t1.genres.get("sci-fi")!).toBeGreaterThan(t1.genres.get("comedy")!);
    expect(t1.genres.get("horror")!).toBeLessThan(0);
    expect(t1.typeBias.movie).toBeGreaterThan(0);

    const g2 = new Map([["tt0000010", ["Sci-Fi"]], ["tt0000011", ["Sci-Fi"]], ["tt0000012", ["Horror"]]]);
    const t2 = buildTasteProfile({ history: [watched("tt0000010", "movie", 3000), watched("tt0000011", "movie", 2900)], library: [], hidden: new Set(["tt0000012"]), genresOf: (id) => g2.get(id) });
    const shelves = todaysShelves([{ type: "series", id: "tt0000100", name: "Finished Show", source: "watched" }, { type: "movie", id: "tt0000101", name: "Saved Film", source: "saved" }], t2);
    expect(shelves.filter((s) => s.kind === "because").map((s) => s.title)).toEqual(["Because you watched Finished Show", "Because you saved Saved Film"]);
    const genreShelves = shelves.filter((s) => s.kind === "catalog" && s.genre).map((s) => `${s.type}:${s.genre}`);
    expect(genreShelves[0]).toBe("movie:Sci-Fi");
    expect(genreShelves).not.toContain("movie:Horror");

    const t3 = buildTasteProfile({ history: [watched("tt0000020", "movie", 5000)], library: [], genresOf: (id) => (id === "tt0000020" ? ["Sci-Fi"] : undefined) });
    expect(pickForMe([movie("tt0000020", "Already Watched", ["Sci-Fi"], "9.0"), movie("tt0000021", "Great Sci-Fi", ["Sci-Fi"], "8.6"), movie("tt0000022", "Low Rated", ["Drama"], "5.2")], new Set(["tt0000020"]), t3, () => 0)?.id).toBe("tt0000021");

    const rows = filmography({ knownFor: "Writing", acting: [movie("tt0000031", "Cameo", ["Drama"])], writing: [movie("tt0000032", "Scripted Hit", ["Drama"])], directing: [] });
    expect([rows.map((r) => r.key), rows[0]!.title]).toEqual([["writing", "acting"], "Writing"]);
  });
});
