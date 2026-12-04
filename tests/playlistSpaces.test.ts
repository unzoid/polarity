import { beforeAll, describe, expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";
import type { MetaPreview } from "../src/lib/types";

const store = memoryStorage();
(globalThis as { localStorage?: unknown }).localStorage = store;

let pl: typeof import("../src/lib/library/playlists");
beforeAll(async () => {
  pl = await import("../src/lib/library/playlists");
  pl.setPlaylistSpace("reset");
  pl.setPlaylistSpace(null);
});

const title = (id: string) => ({ id, type: "movie", name: id }) as MetaPreview;
const saved = (space: string) => JSON.parse(store.m.get(`polar.playlists.${space}`) ?? "null");

describe("playlists across sign-in, sign-out, and background push", () => {
  test("imports local playlists once, shows immediately on active profile, and forgets cleanly", () => {
    const kept = pl.createPlaylist("Weekend", title("tt1"));
    pl.deletePlaylist(pl.createPlaylist("Old")!.id);

    pl.importLocalPlaylists("p1");
    expect(saved("p1").playlists.map((p: { id: string }) => p.id)).toEqual([kept!.id]);
    expect(saved("p1").dirty).toEqual([kept!.id]);
    expect(saved("p1").pulledAt).toBeNull();
    expect(saved("local").playlists).toHaveLength(2);
    pl.importLocalPlaylists("p1");
    expect(saved("p1").playlists).toHaveLength(1);

    pl.setPlaylistSpace("p2");
    expect(pl.playlistChanges().rows).toHaveLength(0);
    pl.importLocalPlaylists("p2");
    expect(pl.playlistChanges().rows.map((r) => r.name)).toEqual(["Weekend"]);

    pl.setPlaylistSpace("p1");
    pl.createPlaylist("Mine");
    expect(saved("p1").playlists).toHaveLength(2);
    pl.forgetPlaylists("p1");
    expect(store.m.has("polar.playlists.p1")).toBe(false);
    expect(pl.playlistChanges().space).toBe("local");
    expect(store.m.has("polar.playlists.p1")).toBe(false);
    pl.forgetPlaylists("p2");
    expect(store.m.has("polar.playlists.p2")).toBe(false);
    pl.forgetPlaylists("local");
    expect(saved("local").playlists).toHaveLength(2);
  });

  test("pushes non-active profiles from storage and ignores receipts for forgotten profiles", () => {
    pl.setPlaylistSpace("p3");
    pl.createPlaylist("Later");
    pl.setPlaylistSpace(null);
    expect(pl.unpushedPlaylists("p3")).toBe(1);
    const lists = pl.playlistChanges("p3");
    expect(lists.space).toBe("p3");
    expect(lists.rows.map((r) => r.name)).toEqual(["Later"]);
    pl.markPlaylistsPushed("p3", lists.receipt);
    expect(pl.unpushedPlaylists("p3")).toBe(0);
    expect(pl.playlistChanges().space).toBe("local");

    pl.setPlaylistSpace("p4");
    pl.createPlaylist("Gone");
    pl.setPlaylistSpace(null);
    const goneLists = pl.playlistChanges("p4");
    pl.forgetPlaylists("p4");
    pl.markPlaylistsPushed("p4", goneLists.receipt);
    expect(store.m.has("polar.playlists.p4")).toBe(false);
  });
});

describe("codec versioning, limits, bulk creation, and batch delete", () => {
  const v2 = Uint8Array.from([2, 9, 9, 9]);

  test("unknown codec bytes round-trip safely on rename and clear on delete (critique H5)", async () => {
    const { decodeItems, encodeItems } = await import("../src/lib/library/playlistCodec");
    const { playlistRows } = await import("../src/lib/library/playlistChecklist");
    expect(decodeItems(v2)).toBeNull();
    const ok = encodeItems([{ id: "tt0000100", type: "movie" }, { id: "kitsu:5", type: "series" }]);
    expect(decodeItems(ok)).toEqual([{ id: "tt0000100", type: "movie" }, { id: "kitsu:5", type: "series" }]);
    expect(decodeItems(ok.subarray(0, ok.length - 2))).toBeNull();
    expect(decodeItems(new Uint8Array())).toBeNull();

    pl.setPlaylistSpace("p5");
    pl.applyRemotePlaylists("p5", [{ id: "n1", name: "From later", items: v2, deleted: false, updatedAt: 10 }], "c1");
    expect(saved("p5").playlists[0]).toMatchObject({ items: [], packed: "\\x02090909" });
    pl.addToPlaylist("n1", title("tt1"));
    expect(pl.unpushedPlaylists("p5")).toBe(0);
    expect(playlistRows(saved("p5").playlists, "tt1")).toEqual([]);
    pl.renamePlaylist("n1", "Renamed");
    expect(pl.playlistChanges().rows.map((r) => [r.name, [...r.items]])).toEqual([["Renamed", [...v2]]]);
    pl.setPlaylistSpace(null);
    pl.setPlaylistSpace("p5");
    expect(saved("p5").playlists[0].packed).toBe("\\x02090909");
    pl.deletePlaylist("n1");
    expect(saved("p5").playlists[0].deleted && saved("p5").playlists[0].packed === undefined).toBe(true);
    pl.setPlaylistSpace(null);
  });

  test("enforces MAX_PLAYLISTS, dedupes imported titles, and supports bulk remove/delete", () => {
    pl.setPlaylistSpace("p6");
    for (let i = 0; i < pl.MAX_PLAYLISTS; i++) expect(pl.createPlaylist(`L${i}`)).not.toBeNull();
    expect(pl.createPlaylist("One too many")).toBeNull();
    pl.deletePlaylist(saved("p6").playlists[0].id);
    expect(pl.createPlaylist("Room again")).not.toBeNull();
    pl.setPlaylistSpace(null);

    const made = pl.createPlaylistOf("Imported", [title("tt3"), title("tt1"), title("tt3"), title("tt2")]);
    expect(made?.items.map((i) => i.id)).toEqual(["tt3", "tt1", "tt2"]);
    expect(made?.name).toBe("Imported");

    const p = pl.createPlaylistOf("Picked", [title("tt1"), title("tt2"), title("tt3"), title("tt4")])!;
    pl.removeManyFromPlaylist(p.id, ["tt3", "tt1", "tt9"]);
    const after = saved("local").playlists.find((x: { id: string }) => x.id === p.id);
    expect(after.items.map((i: { id: string }) => i.id)).toEqual(["tt2", "tt4"]);
    expect(saved("local").dirty).toContain(p.id);

    const same = pl.createPlaylistOf("Same", [title("tt1")])!;
    const before = saved("local").playlists.find((x: { id: string }) => x.id === same.id).updatedAt;
    pl.removeManyFromPlaylist(same.id, ["tt9"]);
    expect(saved("local").playlists.find((x: { id: string }) => x.id === same.id).updatedAt).toBe(before);

    const a = pl.createPlaylist("A")!, b = pl.createPlaylist("B")!;
    pl.deletePlaylists([a.id, b.id]);
    expect(saved("local").playlists.filter((x: { id: string }) => x.id === a.id || x.id === b.id).map((x: { deleted?: boolean }) => x.deleted)).toEqual([true, true]);
  });
});
