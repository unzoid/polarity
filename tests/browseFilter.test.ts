import "./storageStub";
import { expect, test } from "bun:test";
import { browseVisible, NO_RULES, SERIES_CHECKED, showFinished, watchedCandidates } from "../src/lib/catalog/browseFilter";
import { HIDDEN_LIMIT, readHiddenTitles, withHidden, withoutHidden, writeHiddenTitles } from "../src/lib/library/hiddenTitles";
import type { Meta, MetaPreview, Progress } from "../src/lib/types";

const title = (id: string): MetaPreview => ({ id, type: "movie", name: `Film ${id}` });
const shelf = ["tt0000001", "tt0000002", "tt0000003", "tt0000004"].map(title);
const rules = (hidden: string[], watched: string[] = []) => ({ hidden: new Set(hidden), watched: new Set(watched) });
const played = (metaId: string, type: "movie" | "series", position: number, duration = 100): Progress => ({
  metaId, videoId: type === "movie" ? metaId : `${metaId}:1:1`, type, name: metaId, position, duration, updatedAt: 1,
});

test("browseVisible, watchedCandidates, showFinished, and hiddenTitles persistence/cap", () => {
  expect(browseVisible(shelf, NO_RULES)).toBe(shelf);
  expect(browseVisible(undefined, rules(["tt0000001"]))).toBeUndefined();
  expect(browseVisible(shelf, rules(["tt0000002"], ["tt0000004"]))?.map((m) => m.id)).toEqual(["tt0000001", "tt0000003"]);
  expect(browseVisible(shelf, rules(["tt0000009"]))).toBe(shelf);

  const { movies, series } = watchedCandidates([played("tt0000001", "movie", 100), played("tt0000002", "movie", 40), played("tt0000003", "series", 100), played("tt0000004", "series", 10)]);
  expect([[...movies], series.map((s) => s.id)]).toEqual([["tt0000001"], ["tt0000003"]]);
  expect(watchedCandidates(Array.from({ length: SERIES_CHECKED + 5 }, (_, i) => played(`tt${String(i).padStart(7, "0")}`, "series", 100))).series).toHaveLength(SERIES_CHECKED);

  const show: Meta = {
    id: "tt0000005", type: "series", name: "A Show",
    videos: [
      { id: "tt0000005:1:1", title: "One", season: 1, episode: 1, released: "2001-01-01" },
      { id: "tt0000005:1:2", title: "Two", season: 1, episode: 2, released: "2001-01-08" },
      { id: "tt0000005:0:1", title: "Special", season: 0, episode: 1, released: "2001-01-09" },
    ],
  } as Meta;
  const ep = (videoId: string, position: number): Progress => ({ ...played(show.id, "series", position), videoId });
  expect([
    showFinished(show, [ep("tt0000005:1:1", 100), ep("tt0000005:1:2", 100)]),
    showFinished(show, [ep("tt0000005:1:1", 100)]),
    showFinished(show, [ep("tt0000005:1:1", 100), ep("tt0000005:1:2", 50)]),
  ]).toEqual([true, false, false]);

  let list = withHidden(withHidden(withHidden([], title("tt0000001"), 1), title("tt0000002"), 2), title("tt0000001"), 3);
  expect(list.map((h) => h.id)).toEqual(["tt0000001", "tt0000002"]);
  expect(readHiddenTitles(writeHiddenTitles(list))).toEqual(list);
  expect([readHiddenTitles("not json"), readHiddenTitles(JSON.stringify([{ id: "tt0000003", type: "music", name: "x", at: 1 }, { id: 4 }])), writeHiddenTitles([])]).toEqual([[], [], ""]);
  expect(withoutHidden(list, "tt0000001").map((h) => h.id)).toEqual(["tt0000002"]);

  let capped = withHidden([], title("tt0000000"), 0);
  for (let i = 1; i <= HIDDEN_LIMIT; i++) capped = withHidden(capped, title(`tt${String(i).padStart(7, "0")}`), i);
  expect([capped.length, capped.some((h) => h.id === "tt0000000"), capped[0].id]).toEqual([HIDDEN_LIMIT, false, `tt${String(HIDDEN_LIMIT).padStart(7, "0")}`]);
});
