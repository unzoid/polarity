import { describe, expect, test } from "bun:test";
import { AccountError, type PushResult } from "../src/lib/account/backend";
import { pushEach, pushSpace, unpushedCount, type PushDeps } from "../src/lib/account/spacePush";
import type { AnimeLink } from "../src/lib/library/identity";
import type { LocalChanges, Progress, Pushed, SyncLibraryItem } from "../src/lib/types";

const item = (id: string, updatedAt = 1) => ({ id, updatedAt }) as unknown as SyncLibraryItem;
const entry = (videoId: string, updatedAt = 1) => ({ videoId, updatedAt }) as unknown as Progress;
const link = (anilist: number, updatedAt = 1) => ({ anilist, updatedAt }) as unknown as AnimeLink;

function fake(spaces: Record<string, Partial<LocalChanges>>, server: { down?: Set<string>; noLinks?: boolean; unsent?: string[]; full?: PushResult["full"] } = {}) {
  const pushed: Record<string, LocalChanges[keyof LocalChanges][]> = {}, marked: Record<string, Pushed> = {};
  const deps: PushDeps = {
    changes: async (s) => ({ library: spaces[s]?.library ?? [], progress: spaces[s]?.progress ?? [], links: spaces[s]?.links ?? [], pulledAt: null }),
    push: async (s, c) => {
      if (server.down?.has(s)) throw new Error("offline");
      pushed[s] = [c.library, c.progress, c.links];
      return { links: !server.noLinks, unsent: server.unsent ?? [], ...(server.full && { full: server.full }) };
    },
    markPushed: async (s, r) => {
      marked[s] = r;
      const has = (ids: [unknown, number][], id: unknown, at: number) => ids.some(([i, t]) => i === id && t === at);
      spaces[s] = {
        library: spaces[s].library?.filter((i) => !has(r.library, i.id, i.updatedAt)),
        progress: spaces[s].progress?.filter((p) => !has(r.progress, p.videoId, p.updatedAt)),
        links: spaces[s].links?.filter((l) => !has(r.links, l.anilist, l.updatedAt)),
      };
    },
  };
  return { deps, pushed, marked };
}

describe("pushSpace & pushEach", () => {
  test("pushes changes, skips no-ops, handles unsent/noLinks/full/offline, and continues across profiles", async () => {
    const ok = fake({ a: { library: [item("tt1", 5)], progress: [entry("tt2:1:1", 6)] } });
    await pushSpace("a", ok.deps);
    expect([ok.pushed.a, ok.marked.a, await unpushedCount(["a"], ok.deps.changes)]).toEqual([[[item("tt1", 5)], [entry("tt2:1:1", 6)], []], { library: [["tt1", 5]], progress: [["tt2:1:1", 6]], links: [] }, 0]);

    const empty = fake({ a: {} });
    await pushSpace("a", empty.deps);
    expect([empty.pushed.a, empty.marked.a]).toEqual([undefined, undefined]);

    const titled = (metaId: string, videoId: string) => ({ ...entry(videoId), metaId }) as Progress;
    const partial = fake({ a: { library: [item("tt1")], progress: [titled("tt2", "tt2:1:1"), titled("tt5", "tt5"), titled("tt5", "tt5:x")] } }, { unsent: ["tt5"] });
    await pushSpace("a", partial.deps);
    expect([partial.marked.a, await unpushedCount(["a"], partial.deps.changes)]).toEqual([{ library: [["tt1", 1]], progress: [["tt2:1:1", 1]], links: [] }, 2]);

    const noLinks = fake({ a: { library: [item("tt1")], links: [link(1)] } }, { noLinks: true });
    await pushSpace("a", noLinks.deps);
    expect([noLinks.marked.a.links, await unpushedCount(["a"], noLinks.deps.changes)]).toEqual([[], 1]);

    const err = new AccountError("library_limit", "The account's library is full.");
    const full = fake({ a: { library: [item("tt1")], progress: [entry("tt2:1:1")], links: [link(1)] } }, { full: { kinds: ["library", "links"], error: err } });
    expect((await pushSpace("a", full.deps)).full).toBe(err);
    expect([full.marked.a, await unpushedCount(["a"], full.deps.changes)]).toEqual([{ library: [], progress: [["tt2:1:1", 1]], links: [] }, 2]);

    const down = fake({ a: { library: [item("tt1")] } }, { down: new Set(["a"]) });
    await expect(pushSpace("a", down.deps)).rejects.toThrow("offline");
    expect(await unpushedCount(["a"], down.deps.changes)).toBe(1);

    const each = fake({ a: { library: [item("tt1")], progress: [entry("tt1"), entry("tt2")] }, b: { progress: [entry("tt3")], links: [link(5)] }, c: { library: [item("tt4")] } }, { down: new Set(["a"]) });
    await pushEach(["a", "b", "c"], (s) => pushSpace(s, each.deps));
    expect(await unpushedCount(["a", "b", "c"], each.deps.changes)).toBe(3);
  });
});
