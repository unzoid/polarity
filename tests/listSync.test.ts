import "./storageStub";
import { afterEach, describe, expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";
import { anilistAuthorizeUrl, readSignIn, ANILIST_TOKEN_LIFE } from "../src/lib/lists/signIn";
import { afterWatching } from "../src/lib/lists/progressRule";
import { enqueue, flush, pendingOps, type QueueDeps } from "../src/lib/lists/queue";
import { linkName, readLink, type Link } from "../src/lib/lists/linkStore";
import { ListError, SignedOut, type EntryChange, type ListEntry } from "../src/lib/lists/entry";
import { entriesKey, forgetListEntries, noteWatched, seenEntry, setListSpace, setListSyncDeps, syncList, type ListSyncDeps } from "../src/lib/lists/listSync";
import type { ListEpisode } from "../src/lib/anime/playContext";

const b64 = (o: object) => btoa(JSON.stringify(o)).replace(/=+$/, "").replace(/\+/g, "-").replace(/\//g, "_");
const jwt = (claims: object) => `${b64({ alg: "RS256", typ: "JWT" })}.${b64(claims)}.c2lnbmF0dXJlc2lnbmF0dXJl`;
const NOW = 1_800_000_000_000;
const entry = (status: ListEntry["status"], progress: number, repeat = 0): ListEntry => ({ id: 9, mediaId: 5, status, progress, score: 0, repeat, updatedAt: 0 });
const LINK: Link = { token: "TOKEN", expiresAt: NOW + 1000, userId: 7, userName: "x", scoreFormat: "POINT_10", adult: false };

test("sign-in authorize URL and token parsing", () => {
  expect(anilistAuthorizeUrl("")).toBeNull();
  expect(anilistAuthorizeUrl("abc")).toBeNull();
  expect(anilistAuthorizeUrl("1234")).toBe("https://anilist.co/api/v2/oauth/authorize?client_id=1234&response_type=token");

  const withExp = jwt({ sub: "1", exp: NOW / 1000 + 3600 });
  expect(readSignIn(`  ${withExp}\n`, NOW)).toEqual({ token: withExp, expiresAt: NOW + 3600_000 });
  expect(readSignIn(jwt({ sub: "1" }), NOW)?.expiresAt).toBe(NOW + ANILIST_TOKEN_LIFE);
  const frag = jwt({ sub: "1", exp: NOW / 1000 + 10 });
  expect(readSignIn(`polarity://auth/anilist#access_token=${frag}&token_type=Bearer&expires_in=31536000`, NOW)).toEqual({ token: frag, expiresAt: NOW + 31_536_000_000 });
  for (const bad of ["", "hello there", "https://example.com/#state=x", jwt({ exp: NOW / 1000 - 1 }), `${jwt({})}<script>`]) {
    expect(readSignIn(bad, NOW)).toBeNull();
  }
});

test("watching an episode moves the entry as specified", () => {
  const cases: [ListEntry | null, number, number | null, EntryChange | null][] = [
    [null, 1, 12, { status: "CURRENT", progress: 1 }],
    [entry("PLANNING", 0), 3, 12, { status: "CURRENT", progress: 3 }],
    [entry("PAUSED", 5), 3, 12, { status: "CURRENT", progress: 5 }],
    [entry("CURRENT", 4), 5, 12, { progress: 5 }],
    [entry("CURRENT", 6), 5, 12, null],
    [entry("CURRENT", 11), 12, 12, { status: "COMPLETED", progress: 12 }],
    [null, 1, 1, { status: "COMPLETED", progress: 1 }],
    [entry("COMPLETED", 12), 1, 12, { status: "REPEATING", progress: 1 }],
    [entry("COMPLETED", 12), 12, 12, null],
    [entry("REPEATING", 3, 1), 12, 12, { status: "COMPLETED", progress: 12, repeat: 2 }],
    [entry("CURRENT", 2), 30, null, { progress: 30 }],
    [entry("CURRENT", 2), 0, 12, null],
  ];
  for (const [cur, ep, total, expected] of cases) expect(afterWatching(cur, ep, total)).toEqual(expected);
});

test("a link is read back only whole", () => {
  expect(linkName("anilist", null)).toBe("polar.link.anilist.local");
  expect(readLink("{")).toBeUndefined();
  expect(readLink(JSON.stringify({ token: "t", expiresAt: 1 }))).toBeUndefined();
  expect(readLink(JSON.stringify({ token: "t", expiresAt: 1, userId: 2, userName: "someone" }))).toEqual({
    token: "t", expiresAt: 1, userId: 2, userName: "someone", scoreFormat: "POINT_10", adult: false,
  });
});

function deps(over: Partial<Omit<QueueDeps, "client">> & { client?: Partial<QueueDeps["client"]> } = {}) {
  const storage = memoryStorage();
  let link: Link | undefined = { ...LINK };
  const saved: [number, EntryChange][] = [], removed: number[] = [];
  const entries = new Map<number, ListEntry>();
  const { client: overClient, ...rest } = over;
  const d: QueueDeps = {
    storage,
    liveLink: async (_s, renew) => (link?.refused || renew ? undefined : link),
    saveLink: async (_s, l) => void (link = l),
    client: {
      name: "AniList",
      entryFor: async (_u, m) => entries.get(m) ?? null,
      saveEntry: async (m, c) => (saved.push([m, c]), { ...entry("CURRENT", 0), mediaId: m }),
      deleteEntry: async (id) => void removed.push(id),
      ...overClient,
    },
    ...rest,
  };
  return { d, saved, removed, entries, link: () => link };
}

test("queue coalesces episodes, drops covered ops on remove, and never holds tokens", () => {
  const s = memoryStorage();
  enqueue("anilist", "p", { kind: "watched", mediaId: 5, episode: 2, total: 12 }, s);
  enqueue("anilist", "p", { kind: "watched", mediaId: 5, episode: 3, total: 12 }, s);
  enqueue("anilist", "p", { kind: "watched", mediaId: 6, episode: 1, total: 12 }, s);
  expect(pendingOps("anilist", "p", s).map((o) => o.kind === "watched" && o.episode)).toEqual([3, 1]);
  expect(s.getItem("polar.lists.queue.anilist.p")).not.toContain("TOKEN");
  enqueue("anilist", "p", { kind: "remove", mediaId: 5 }, s);
  expect(pendingOps("anilist", "p", s)).toEqual([{ kind: "watched", mediaId: 6, episode: 1, total: 12 }, { kind: "remove", mediaId: 5 }]);
  expect(pendingOps("anilist", "other", s)).toEqual([]);
});

test("flush sends in order, reading each entry first", async () => {
  const t = deps();
  t.entries.set(5, entry("COMPLETED", 12));
  t.entries.set(8, entry("CURRENT", 1));
  enqueue("anilist", "p", { kind: "watched", mediaId: 5, episode: 1, total: 12 }, t.d.storage);
  enqueue("anilist", "p", { kind: "set", mediaId: 6, change: { score: 8 } }, t.d.storage);
  enqueue("anilist", "p", { kind: "remove", mediaId: 8 }, t.d.storage);
  expect(await flush("anilist", "p", t.d)).toBe("done");
  expect(t.saved).toEqual([[5, { status: "REPEATING", progress: 1 }], [6, { score: 8 }]]);
  expect(t.removed).toEqual([9]);
  expect(pendingOps("anilist", "p", t.d.storage)).toEqual([]);
});

test("offline keeps the queue; a refused token marks the link and keeps it too", async () => {
  const off = deps({ client: { entryFor: async () => Promise.reject(new TypeError("Failed to fetch")) } });
  enqueue("anilist", "p", { kind: "watched", mediaId: 5, episode: 1, total: 12 }, off.d.storage);
  expect(await flush("anilist", "p", off.d)).toBe("offline");
  expect(pendingOps("anilist", "p", off.d.storage)).toHaveLength(1);

  const busy = deps({ client: { saveEntry: async () => Promise.reject(new ListError("busy", 503)) } });
  enqueue("anilist", "p", { kind: "set", mediaId: 5, change: { score: 1 } }, busy.d.storage);
  expect(await flush("anilist", "p", busy.d)).toBe("offline");
  expect(pendingOps("anilist", "p", busy.d.storage)).toHaveLength(1);

  const out = deps({ client: { entryFor: async () => Promise.reject(new SignedOut()) } });
  enqueue("anilist", "p", { kind: "watched", mediaId: 5, episode: 1, total: 12 }, out.d.storage);
  expect(await flush("anilist", "p", out.d)).toBe("signed-out");
  expect(out.link()?.refused).toBe(true);
  expect(pendingOps("anilist", "p", out.d.storage)).toHaveLength(1);
  expect(await flush("anilist", "p", out.d)).toBe("signed-out");
});

test("a change AniList rejects is dropped so the rest still go", async () => {
  let first = true;
  const t = deps({
    client: {
      saveEntry: async (m, c) => {
        if (first) { first = false; throw new ListError("validation", 400); }
        t.saved.push([m, c]);
        return entry("CURRENT", 0);
      },
    },
  });
  enqueue("anilist", "p", { kind: "set", mediaId: 5, change: { score: 99 } }, t.d.storage);
  enqueue("anilist", "p", { kind: "set", mediaId: 6, change: { score: 1 } }, t.d.storage);
  expect(await flush("anilist", "p", t.d)).toBe("done");
  expect(t.saved).toEqual([[6, { score: 1 }]]);
});

describe("list sync (#83)", () => {
  const episodes: Record<string, ListEpisode> = {
    "tt0000106:1:1": { anilist: 5, episode: 1, total: 2 },
    "tt0000106:1:2": { anilist: 5, episode: 2, total: 2 },
  };
  function setup(over: Partial<ListSyncDeps> = {}) {
    const storage = memoryStorage();
    const flushed: (string | null)[] = [], looked: number[] = [];
    let changes: ListEntry[] = [];
    const linked = async (service: string, space: string | null) => (service === "anilist" && space === "linked" ? LINK : undefined);
    const d: ListSyncDeps = {
      storage, getLink: linked, liveLink: linked,
      listEpisode: (v) => episodes[v],
      flush: async (_s, space) => (flushed.push(space), "done"),
      changedSince: async (_s, _u, since) => (looked.push(since), changes.filter((e) => e.updatedAt > since)),
      ...over,
    };
    setListSyncDeps(d);
    return { d, storage, flushed, looked, setChanges: (c: ListEntry[]) => void (changes = c) };
  }
  afterEach(() => setListSyncDeps(undefined));

  test("episodes watched in a linked profile are queued and sent; unlinked or unknown videos are skipped", async () => {
    const t = setup();
    setListSpace("unlinked");
    await syncList();
    await noteWatched(["tt0000106:1:1"]);
    expect(pendingOps("anilist", "unlinked", t.storage)).toEqual([]);
    setListSpace("linked");
    await syncList();
    await noteWatched(["tt0000999:1:1"]);
    expect(pendingOps("anilist", "linked", t.storage)).toEqual([]);
    expect(t.flushed).toEqual([]);
    await noteWatched(["tt0000106:1:1", "tt0000999:1:1", "tt0000106:1:2"]);
    expect(pendingOps("anilist", "linked", t.storage)).toEqual([{ kind: "watched", mediaId: 5, episode: 2, total: 2 }]);
    expect(t.flushed).toContain("linked");
  });

  test("starting a profile pulls changes since last time, caches without token, and forgets cleanly", async () => {
    const t = setup();
    const at = (mediaId: number, updatedAt: number): ListEntry => ({ id: mediaId * 10, mediaId, status: "CURRENT", progress: 1, score: 0, repeat: 0, updatedAt });
    t.setChanges([at(5, 100), at(6, 90)]);
    setListSpace("linked");
    await syncList();
    expect(t.looked).toEqual([0]);
    expect(seenEntry("anilist", 6, "linked")?.updatedAt).toBe(90);
    t.setChanges([at(6, 120), at(5, 100)]);
    setListSpace("linked");
    await syncList();
    expect(t.looked).toEqual([0, 100]);
    expect(seenEntry("anilist", 6, "linked")?.updatedAt).toBe(120);
    expect(seenEntry("anilist", 5, "linked")?.updatedAt).toBe(100);
    expect(t.storage.getItem(entriesKey("anilist", "linked"))).not.toContain("TOKEN");
    forgetListEntries("anilist", "linked");
    expect(seenEntry("anilist", 5, "linked")).toBeUndefined();
  });

  test("a switch to another profile mid-send still looks at the new one's list", async () => {
    let release = () => {};
    const t = setup({
      changedSince: async (_s, _u, since) => (t.looked.push(since), await new Promise<void>((r) => (release = r)), []),
    });
    setListSpace("unlinked");
    setListSpace("linked");
    const done = syncList();
    for (let i = 0; i < 20 && !t.looked.length; i++) await Promise.resolve();
    expect(t.looked).toEqual([0]);
    release();
    await done;
    expect(t.looked).toEqual([0]);
  });
});
