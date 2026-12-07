import { beforeAll, describe, expect, test } from "bun:test";
import "./storageStub";
import { memoryStorage } from "./helpers/stubs";
import { count, likeTemplate, listOf, storedJson } from "../src/lib/parse";
import {
  fromLibraryRow, fromLinkRow, fromPlaylistRow, fromProgressRow,
  syncableId, toLibraryRow, toLibraryRows, toProgressRows,
} from "../src/lib/account/supabase";
import { readProfile } from "../src/lib/account/backend";
import { playContextStore } from "../src/lib/anime/playContext";
import type { Progress } from "../src/lib/types";

let playlists: typeof import("../src/lib/library/playlists");
let prefs: typeof import("../src/lib/settings/prefs");
let keybinds: typeof import("../src/lib/settings/keybinds");
beforeAll(async () => {
  [playlists, prefs, keybinds] = await Promise.all([
    import("../src/lib/library/playlists"),
    import("../src/lib/settings/prefs"),
    import("../src/lib/settings/keybinds"),
  ]);
});

describe("parse helpers", () => {
  test("count takes whole numbers ≥ 0, numeric strings included (Postgres bigint)", () => {
    expect([0, 42, "42", -1, 1.5, "", "x", null, NaN, 2 ** 60].map(count)).toEqual([
      0, 42, 42, undefined, undefined, undefined, undefined, undefined, undefined, undefined,
    ]);
  });

  test("listOf leaves out what the reader refuses", () => {
    expect(listOf([1, "2", -3, {}], count)).toEqual([1, 2]);
    expect(listOf({ length: 1 }, count)).toEqual([]);
  });

  test("storedJson: nothing for missing or unparseable", () => {
    const s = memoryStorage([["ok", "[1]"], ["bad", "{"]]);
    expect(storedJson(s, "ok")).toEqual([1]);
    expect(storedJson(s, "bad")).toBeUndefined();
    expect(storedJson(s, "none")).toBeUndefined();
    expect(storedJson(undefined, "ok")).toBeUndefined();
  });

  test("likeTemplate keeps known keys of the same kind; optional ones take any primitive", () => {
    const tpl = { a: 1, b: "x", c: [] as string[], d: null as string | null, e: true };
    expect(likeTemplate(tpl, { a: "1", b: "y", c: {}, d: "key", e: false, f: 1 })).toEqual({ b: "y", d: "key", e: false });
    expect(likeTemplate(tpl, { d: { x: 1 } })).toEqual({});
    expect(likeTemplate(tpl, "nope")).toEqual({});
  });
});

describe("what localStorage kept (critique M9)", () => {
  test("a playlist space from before `dirty` loads instead of crashing the module", () => {
    expect(playlists.readSpace({ playlists: [{ id: "a", name: "Old", items: [], updatedAt: 1 }] })).toEqual({
      playlists: [{ id: "a", name: "Old", items: [], updatedAt: 1 }], dirty: [], pulledAt: null,
    });
  });

  test("bad playlists and items are left out, dirty ids only for playlists that exist", () => {
    const space = playlists.readSpace({
      playlists: [
        { id: "a", name: "Mixed", updatedAt: 5, deleted: true, items: [{ id: "tt1", type: "movie", name: "One" }, { id: "tt2", type: "show" }, null] },
        { name: "no id" },
        "junk",
      ],
      dirty: ["a", "gone", 3],
      pulledAt: 7,
    });
    expect(space).toEqual({
      playlists: [{ id: "a", name: "Mixed", updatedAt: 5, deleted: true, items: [{ id: "tt1", type: "movie", name: "One" }] }],
      dirty: ["a"],
      pulledAt: null,
    });
    expect(playlists.readSpace([1, 2])).toEqual({ playlists: [], dirty: [], pulledAt: null });
  });

  test("prefs of the wrong kind fall back to the default", () => {
    expect(prefs.readPrefs({ animeEnabled: "yes", animeTitles: "romaji", nope: 1 })).toEqual({ animeTitles: "romaji" });
    expect(prefs.readPrefs("{not json")).toEqual({});
  });

  test("key bindings: unknown actions and non-strings are dropped, at most two each", () => {
    expect(keybinds.readBindings({ search: ["/", 5, "x", "y"], nope: ["a"], toggleTv: "F10" })).toEqual({ search: ["/", "x"] });
    expect(keybinds.readBindings(null)).toEqual({});
  });

  test("cached profiles need an id; a strange avatar becomes a known one", () => {
    expect(readProfile({ name: "x" })).toBeUndefined();
    const p = readProfile({ id: "p1", name: 3, avatar: "???", position: "2" });
    expect(p).toMatchObject({ id: "p1", name: "", position: 2 });
    expect(typeof p?.avatar).toBe("string");
  });

  test("anime play context: damaged titles and fields are left out", () => {
    const s = memoryStorage([
      ["polar.animePlayContext.v1", JSON.stringify({ tt1: { mal: "21", eps: { "tt1:1:2": 2, "tt1:1:3": "x" }, filler: [3, "4", -1], at: 9 }, tt2: 5 })],
    ]);
    const ctx = playContextStore(s);
    expect(ctx.episode("tt1:1:2")).toMatchObject({ mal: 21, episode: 2 });
    expect(ctx.episode("tt1:1:3")).toBeUndefined();
  });
});

describe("pulled rows (critique M9)", () => {
  const lib = { meta_id: "tt1", kind: 0, added_at: "10", updated_at: 12_345, synced_at: "s" };
  const watched = (videoId: string, season: number | undefined, episode: number | undefined, updatedAt: number): Progress => ({
    metaId: "tt2", videoId, type: "series", name: "Two", poster: "p", episodeTitle: "Ep",
    season, episode, position: 312.4, duration: 1400, updatedAt,
  });

  test("library rows: no name or poster, seconds back to ms, removals by kind, misfits left out", () => {
    expect(fromLibraryRow(lib)).toEqual({ id: "tt1", type: "movie", name: "", poster: null, addedAt: 10_000, deleted: false, updatedAt: 12_345 });
    expect(fromLibraryRow({ ...lib, added_at: 12 })?.addedAt).toBe(12_345);
    expect(fromLibraryRow({ ...lib, kind: 1 })?.type).toBe("series");
    expect(fromLibraryRow({ ...lib, kind: 129 })).toMatchObject({ type: "", deleted: true });
    for (const bad of [{ kind: 2 }, { kind: null }, { meta_id: "" }, { added_at: -1 }, { updated_at: "soon" }]) {
      expect(fromLibraryRow({ ...lib, ...bad })).toBeUndefined();
    }
    expect(fromLibraryRow(null)).toBeUndefined();
  });

  test("library rows round-trip apart from names and pictures", () => {
    const item = { id: "tt1", type: "series" as const, name: "One", poster: "p", addedAt: 10_000, deleted: false, updatedAt: 12_345 };
    const { profile_id, ...row } = toLibraryRow("p1", item);
    expect(profile_id).toBe("p1");
    expect(row).toEqual({ meta_id: "tt1", kind: 1, added_at: 10, updated_at: 12_345 });
    expect(fromLibraryRow(row)).toEqual({ ...item, name: "", poster: null });
    expect(toLibraryRow("p1", { ...item, type: "", deleted: true }).kind).toBe(128);
  });

  test("progress: one row per title holding its newest entry, unless every episode is asked for", () => {
    const list = [watched("tt2:1:3", 1, 3, 99), watched("tt2:1:4", 1, 4, 120), { ...watched("tt3", undefined, undefined, 5), metaId: "tt3", type: "movie" as const }];
    const rows = toProgressRows("p1", list, false).rows;
    expect(rows.map((r) => [r.meta_id, r.kind, r.updated_at])).toEqual([["tt2", 1, 120], ["tt3", 0, 5]]);
    expect(fromProgressRow(rows[0])).toEqual([{ metaId: "tt2", type: "series", name: "", videoId: "tt2:1:4", season: 1, episode: 4, position: 312, duration: 1400, updatedAt: 120 }]);
    expect(fromProgressRow(toProgressRows("p1", list, true).rows[0])!.map((p) => [p.videoId, p.updatedAt])).toEqual([["tt2:1:3", 99], ["tt2:1:4", 120]]);
  });

  test("titles the server would refuse stay on this device (#110)", () => {
    expect([syncableId("tt1"), syncableId("x".repeat(200)), syncableId("é".repeat(101)), syncableId("tt1\n"), syncableId("")]).toEqual([true, true, false, false, false]);
    const item = { id: "tt1", type: "movie", name: "", poster: null, addedAt: 1000, deleted: false, updatedAt: 1000 } as const;
    expect(toLibraryRows("p1", [item, { ...item, id: "tt\t2" }]).map((r) => r.meta_id)).toEqual(["tt1"]);
    const long = { ...watched("tt2:1:3", 1, 3, 99), videoId: "x".repeat(600) };
    const bad = { ...watched("tt2:1:3", 1, 3, 99), metaId: "tt\n2" };
    expect(toProgressRows("p1", [long, bad], false)).toEqual({ rows: [], unsent: ["tt2"] });
    expect(toProgressRows("p1", [long, bad], true).rows.map((r) => r.meta_id)).toEqual(["tt2"]);
  });

  test("progress: a few seconds of another episode never becomes the title's one row", () => {
    const list = [watched("tt2:1:2", 1, 2, 100), { ...watched("tt2:2:1", 2, 1, 200), position: 12 }, { ...watched("tt4:1:1", 1, 1, 300), metaId: "tt4", position: 3 }];
    const rows = toProgressRows("p1", list, false).rows;
    expect(rows.map((r) => [r.meta_id, r.updated_at])).toEqual([["tt2", 100]]);
    expect(fromProgressRow(rows[0])!.map((p) => p.videoId)).toEqual(["tt2:1:2"]);
    expect(toProgressRows("p1", list, true).rows.map((r) => r.meta_id)).toEqual(["tt2", "tt4"]);
  });

  test("progress: a reset reaches the account, so other devices and a new sign-in see it reset (#468)", () => {
    const before = [watched("tt2:1:3", 1, 3, 99), watched("tt2:1:4", 1, 4, 120)];
    const reset = [{ ...before[0], position: 0, updatedAt: 300 }, { ...before[1], position: 0, updatedAt: 301 }];
    const row = toProgressRows("p1", reset, false).rows[0];
    expect([row.meta_id, row.updated_at]).toEqual(["tt2", 301]);
    const pulled = fromProgressRow(row)!;
    expect(pulled.map((p) => [p.videoId, p.position, p.updatedAt])).toEqual([["tt2:1:3", 0, 300], ["tt2:1:4", 0, 301]]);
    for (const p of pulled) expect(p.updatedAt).toBeGreaterThan(before.find((b) => b.videoId === p.videoId)!.updatedAt);
  });

  test("progress: Mark as Unwatched goes with the episode still being watched; a short stop doesn't replace it (#468)", () => {
    const list = [watched("tt2:1:5", 1, 5, 200), { ...watched("tt2:1:2", 1, 2, 250), position: 0 }, { ...watched("tt2:1:1", 1, 1, 150), position: 0 }];
    expect(fromProgressRow(toProgressRows("p1", list, false).rows[0])!.map((p) => [p.videoId, p.position])).toEqual([["tt2:1:2", 0], ["tt2:1:5", 312]]);
  });

  test("progress: on a one-entry server the oldest resets give way to the size limit; the started entry stays (#468, #110)", () => {
    const started = watched("tt2:1:1", 1, 1, 100);
    const resets = Array.from({ length: 200 }, (_, i) => ({ ...watched(`tt2:2:${i + 1}`, 2, i + 1, 1000 + i), position: 0 }));
    const row = toProgressRows("p1", [started, ...resets], false).rows[0];
    expect(row.entries.length / 2 - 1).toBeLessThanOrEqual(512);
    const pulled = fromProgressRow(row)!;
    expect(pulled.some((p) => p.videoId === "tt2:1:1" && p.position === 312)).toBe(true);
    expect(pulled.some((p) => p.videoId === "tt2:2:200")).toBe(true);
    expect(pulled.some((p) => p.videoId === "tt2:2:1")).toBe(false);
  });

  test("progress: films with null season/episode push and come back as films; unpackable titles are named (#94)", () => {
    const film = { ...watched("tt3", undefined, undefined, 5), metaId: "tt3", type: "movie" as const, season: null, episode: null } as unknown as Progress;
    const { rows, unsent } = toProgressRows("p1", [watched("tt2:1:3", 1, 3, 99), film], false);
    expect(unsent).toEqual([]);
    expect(rows.map((r) => r.meta_id)).toEqual(["tt2", "tt3"]);
    expect(fromProgressRow(rows[1])).toEqual([{ metaId: "tt3", type: "movie", name: "", videoId: "tt3", position: 312, duration: 1400, updatedAt: 5 }]);

    const bad = { ...watched("tt5", -1, undefined, 7), metaId: "tt5", type: "movie" as const };
    const packed = toProgressRows("p1", [watched("tt2:1:3", 1, 3, 99), bad], true);
    expect(packed.rows.map((r) => r.meta_id)).toEqual(["tt2"]);
    expect(packed.unsent).toEqual(["tt5"]);
  });

  test("progress, link, and playlist rows reject invalid fields", () => {
    const row = toProgressRows("p1", [watched("tt2:1:3", 1, 3, 99)], false).rows[0];
    for (const bad of [{ entries: "\\x02" }, { entries: "zz" }, { kind: 5 }, { updated_at: "x" }]) {
      expect(fromProgressRow({ ...row, ...bad })).toBeUndefined();
    }
    expect(fromProgressRow(toProgressRows("p1", [watched("tt2:1:3", 2 ** 33, 3, 99)], false).rows[0])).toEqual([]);

    expect(fromLinkRow({ anilist: 1, canonical: "", mal: null, kitsu: null, updated_at: 1 })).toBeUndefined();
    expect(fromLinkRow({ anilist: "x", canonical: "tt1", updated_at: 1 })).toBeUndefined();

    const pl = { id: "p", name: "L", items: "\\x0102", deleted: false, updated_at: 3 };
    expect(fromPlaylistRow(pl)).toEqual({ id: "p", name: "L", items: new Uint8Array([1, 2]), deleted: false, updatedAt: 3 });
    expect(fromPlaylistRow({ ...pl, items: "\\x0g" })).toBeUndefined();
    expect(fromPlaylistRow({ ...pl, items: "\\x012" })).toBeUndefined();
  });
});
