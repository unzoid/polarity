import { describe, expect, test } from "bun:test";
import {
  addonCatalogs, addonHomeCatalogs, browsable, catalogExtra, catalogKey, catalogTitle,
  homeCatalogs, homeReady, readHomeCatalogs, searchable, withAddonOnHome, withCatalogMoved,
  writeHomeCatalogs, type AddonCatalog,
} from "../src/lib/catalog/addonCatalogs";
import type { InstalledAddon, ManifestCatalog } from "../src/lib/types";

const addon = (id: string, catalogs: unknown[] | undefined, name = `Addon ${id}`): InstalledAddon => ({
  manifestUrl: `https://${id}.example.com/manifest.json`,
  manifest: { id, version: "1.0.0", name, types: ["movie", "series"], resources: ["catalog"], catalogs: catalogs as ManifestCatalog[] },
});
const lists = addon("lists", [
  { type: "movie", id: "picks", name: "Picks", extra: [{ name: "genre", options: ["Drama", "Comedy"] }, { name: "skip" }] },
  { type: "series", id: "weekend", name: "Weekend" },
  { type: "movie", id: "by-genre", name: "By Genre", extra: [{ name: "genre", options: ["Drama"], isRequired: true }] },
  { type: "movie", id: "find", name: "Find", extra: [{ name: "search", isRequired: true }] },
  { type: "movie", id: "by-year", name: "By Year", extra: [{ name: "year", isRequired: true }] },
  { type: "movie", id: "genre-no-options", extra: [{ name: "genre", isRequired: true }] },
]);
const streams = addon("streams", [{ type: "movie", id: "top", name: "Top", extra: [{ name: "search" }] }]);
const all = addonCatalogs([lists, streams]);
const byId = (id: string, addonId = "lists") => all.find((c) => c.id === id && c.addon === addonId)!;

describe("manifest catalogs & Home rows (#206)", () => {
  test("parses extras, filters malformed/unsupported entries, and classifies placement & request extras", () => {
    expect(byId("picks")).toMatchObject({ addon: "lists", addonName: "Addon lists", type: "movie", name: "Picks", genres: ["Drama", "Comedy"], genreRequired: false, pages: true, search: false });
    expect(byId("by-genre")).toMatchObject({ genres: ["Drama"], genreRequired: true, pages: false });
    expect(byId("find")).toMatchObject({ search: true, searchRequired: true });
    expect(byId("by-year").unusable).toBe(true);
    expect(byId("genre-no-options")).toMatchObject({ name: "genre-no-options", genres: [], genreRequired: true });
    expect(catalogTitle(byId("picks"))).toBe("Picks · Addon lists");

    const odd = addon("odd", [
      { type: "channel", id: "radio" }, { type: "movie" }, { type: "movie", id: "  " }, "nonsense", null,
      { type: "series", id: "a", extra: "not a list" }, { type: "series", id: "a", name: "Again" },
      { type: "movie", id: "b", extra: [{ name: "" }, { options: ["x"] }, { name: "genre", options: ["Drama", 3, ""] }] },
    ]);
    const found = addonCatalogs([odd, addon("none", undefined)]);
    expect(found.map((c) => [c.type, c.id])).toEqual([["series", "a"], ["movie", "b"]]);
    expect([found[0].name, found[1].genres]).toEqual(["a", ["Drama"]]);
    expect(all.map((c) => `${c.addon}/${c.id}`).slice(-2)).toEqual(["lists/genre-no-options", "streams/top"]);

    const where = (c: AddonCatalog) => [homeReady(c), browsable(c), searchable(c)];
    expect([
      where(byId("picks")), where(byId("weekend")), where(byId("by-genre")), where(byId("genre-no-options")),
      where(byId("find")), where(byId("by-year")), where(byId("top", "streams")),
    ]).toEqual([[true, true, false], [true, true, false], [false, true, false], [false, false, false], [false, false, true], [false, false, false], [true, true, true]]);

    expect(catalogExtra(byId("picks"), { genre: "Drama", skip: 8, search: "x" })).toEqual([["genre", "Drama"], ["skip", "8"]]);
    expect(catalogExtra(byId("picks"), { skip: 0 })).toEqual([]);
    expect(catalogExtra(byId("weekend"), { genre: "Drama", skip: 8 })).toEqual([]);
    expect(catalogExtra(byId("by-genre"), {})).toEqual([["genre", "Drama"]]);
    expect(catalogExtra(byId("find"), { search: "lighthouse" })).toEqual([["search", "lighthouse"]]);
  });

  test("toggles, orders, moves, appends new catalogs, and persists home catalog settings", () => {
    const none = readHomeCatalogs("");
    expect(none).toEqual({ on: [], order: [] });
    expect(homeCatalogs(all, none)).toEqual([]);

    const on = withAddonOnHome(none, "lists", true);
    expect(homeCatalogs(all, on).map((c) => c.id)).toEqual(["picks", "weekend"]);
    expect(homeCatalogs(all, withAddonOnHome(on, "lists", false))).toEqual([]);
    expect(withAddonOnHome(on, "lists", true).on).toEqual(["lists"]);

    const both = withAddonOnHome(withAddonOnHome(none, "streams", true), "lists", true);
    expect(homeCatalogs(all, both).map((c) => `${c.addon}/${c.id}`)).toEqual(["lists/picks", "lists/weekend", "streams/top"]);

    const weekend = byId("weekend");
    const moved = withCatalogMoved(all, on, weekend, -1);
    expect(addonHomeCatalogs(all, moved, "lists").map((c) => c.id)).toEqual(["weekend", "picks"]);
    expect(withCatalogMoved(all, moved, weekend, -1)).toBe(moved);
    expect(addonHomeCatalogs(all, withCatalogMoved(all, moved, weekend, 1), "lists").map((c) => c.id)).toEqual(["picks", "weekend"]);
    expect(withCatalogMoved(all, { ...moved, order: ["x", ...moved.order] }, byId("picks"), 1).order[0]).toBe("x");
    expect(homeCatalogs(all, { on: ["lists"], order: [catalogKey(weekend)] }).map((c) => c.id)).toEqual(["weekend", "picks"]);

    expect(readHomeCatalogs(writeHomeCatalogs(moved))).toEqual(moved);
    for (const bad of ["{", "null", "[]", '{"on":"lists","order":[1,"k"]}']) expect(readHomeCatalogs(bad).on).toEqual([]);
    expect(readHomeCatalogs('{"on":["a",2],"order":[1,"k"]}')).toEqual({ on: ["a"], order: ["k"] });
  });
});
