import "./storageStub";
import { afterEach, describe, expect, test } from "bun:test";
import { ListError, SignedOut, type Link, type ListEntry, type Relay, type RelayRequest } from "../src/lib/lists";
import { linkMal, NotASignIn, type LinkingDeps } from "../src/lib/lists/linking";
import { readLink } from "../src/lib/lists/linkStore";
import { noteWatched, setListSpace, setListSyncDeps, syncList } from "../src/lib/lists/listSync";
import { malChangedSince, malDeleteEntry, malEntryFor, malForm, malSaveEntry, malViewer, malWholeList, readMalItem, readMalStatus } from "../src/lib/lists/malList";
import { finishMalSignIn, MAL_REDIRECT, NoPendingSignIn, pendingKey, readMalCode, readTokens, startMalSignIn, type TokenRelay } from "../src/lib/lists/malSignIn";
import { enqueue, flush, pendingOps, type QueueDeps } from "../src/lib/lists/queue";
import { liveLink, listClient, type ListClient, type LiveLinkDeps } from "../src/lib/lists/services";
import { memoryStorage } from "./helpers/stubs";

const NOW = 1_800_000_000_000;
const CLIENT = "0123456789abcdef";
const status = { status: "watching", score: 7, num_episodes_watched: 3, is_rewatching: false, num_times_rewatched: 0, updated_at: "2026-01-02T03:04:05+00:00" };

function relay(answer: (req: RelayRequest) => { status: number; body?: unknown }) {
  const asked: RelayRequest[] = [];
  const send: Relay = async (req) => {
    asked.push(req);
    const { status, body } = answer(req);
    return { status, body: body === undefined ? "" : JSON.stringify(body) };
  };
  return { send, asked };
}

describe("reading and asking MAL", () => {
  test("list status, item parsing and form encoding", () => {
    expect(readMalStatus(status, 21)).toEqual({ id: 21, mediaId: 21, status: "CURRENT", progress: 3, score: 7, repeat: 0, updatedAt: 1767323045 });
    for (const [patch, expected] of [
      [{ status: "completed", is_rewatching: true }, "REPEATING"], [{ status: "on_hold" }, "PAUSED"], [{ status: "plan_to_watch" }, "PLANNING"],
    ] as const) expect(readMalStatus({ ...status, ...patch }, 21)?.status).toBe(expected);
    expect(readMalStatus({ ...status, status: "something" }, 21)).toBeUndefined();
    expect(readMalStatus(status, 0)).toBeUndefined();
    expect(readMalStatus(null, 21)).toBeUndefined();

    const item = {
      node: { id: 30, title: "Kaze no Tani", alternative_titles: { en: "Valley Wind" }, main_picture: { large: "https://media.example.com/30.jpg" }, num_episodes: 0, media_type: "movie", nsfw: "white" },
      list_status: { ...status, status: "completed" },
    };
    expect(readMalItem(item)).toMatchObject({ mediaId: 30, status: "COMPLETED", episodes: null, format: "MOVIE", title: "Valley Wind", poster: "https://media.example.com/30.jpg", isAdult: false });
    expect(readMalItem({ ...item, node: { ...item.node, nsfw: "black", alternative_titles: {} } })).toMatchObject({ isAdult: true, title: "Kaze no Tani" });
    expect(readMalItem({ node: item.node })).toBeUndefined();

    expect(malForm({ progress: 4 })).toEqual([["num_watched_episodes", "4"]]);
    expect(malForm({ status: "CURRENT", progress: 1 })).toEqual([["status", "watching"], ["is_rewatching", "false"], ["num_watched_episodes", "1"]]);
    expect(malForm({ status: "REPEATING", progress: 1 })).toEqual([["status", "completed"], ["is_rewatching", "true"], ["num_watched_episodes", "1"]]);
    expect(malForm({ status: "COMPLETED", progress: 12, repeat: 2 })).toContainEqual(["num_times_rewatched", "2"]);
    expect(malForm({ score: 7.6 })).toEqual([["score", "8"]]);
    expect(malForm({ score: 40 })).toEqual([["score", "10"]]);
  });

  test("viewer, entry CRUD, errors and paging", async () => {
    const r = relay((req) =>
      req.path === "users/@me" ? { status: 200, body: { id: 77, name: "Someone" } }
      : req.path === "anime/21" && req.method === "GET" ? { status: 200, body: { id: 21, my_list_status: status } }
      : req.path === "anime/22" ? { status: 200, body: { id: 22 } }
      : req.method === "PATCH" ? { status: 200, body: { ...status, num_episodes_watched: 4 } }
      : req.method === "DELETE" ? { status: req.path.includes("/23/") ? 404 : 200 } : { status: 404 },
    );
    const caller = { token: "TOKEN", relay: r.send };
    expect(await malViewer(caller)).toEqual({ id: 77, name: "Someone", scoreFormat: "POINT_10", adult: false });
    expect((await malEntryFor(77, 21, caller))?.progress).toBe(3);
    expect(await malEntryFor(77, 22, caller)).toBeNull();
    expect(await malEntryFor(77, 99, caller)).toBeNull();
    expect((await malSaveEntry(21, { progress: 4 }, caller)).progress).toBe(4);
    expect(r.asked.at(-1)).toMatchObject({ method: "PATCH", path: "anime/21/my_list_status", form: [["num_watched_episodes", "4"]], token: "TOKEN" });
    await malDeleteEntry(21, caller);
    await malDeleteEntry(23, caller);

    const errCaller = (s: number) => ({ token: "TOKEN", relay: relay(() => ({ status: s, body: { error: "x", message: "m" } })).send });
    await expect(malViewer(errCaller(401))).rejects.toBeInstanceOf(SignedOut);
    await expect(malViewer(errCaller(403))).rejects.toMatchObject({ status: 429 });
    await expect(malViewer(errCaller(500))).rejects.toBeInstanceOf(ListError);
    await expect(malViewer({ token: "TOKEN", relay: async () => Promise.reject({ code: "upstream", message: "no route" }) })).rejects.toBeInstanceOf(TypeError);

    const item = (id: number, updated: string) => ({ node: { id, title: `Show ${id}` }, list_status: { ...status, updated_at: updated } });
    const paged = relay((req) => {
      const offset = Number(req.query.find(([k]) => k === "offset")?.[1] ?? 0);
      if (offset === 0 && req.query.some(([k]) => k === "sort")) return { status: 200, body: { data: [item(1, "2026-01-03T00:00:00Z"), item(2, "2026-01-01T00:00:00Z")] } };
      return { status: 200, body: offset === 0 ? { data: [item(1, "2026-01-01T00:00:00Z")], paging: { next: "https://api.myanimelist.net/v2/next" } } : { data: [item(2, "2026-01-01T00:00:00Z")], paging: {} } };
    });
    expect((await malWholeList(77, { token: "TOKEN", relay: paged.send })).map((e) => e.mediaId)).toEqual([1, 2]);
    expect(paged.asked.map((a) => a.query.find(([k]) => k === "offset")?.[1])).toEqual(["0", "1000"]);
    expect(paged.asked[0].query).toContainEqual(["nsfw", "true"]);
    expect((await malChangedSince(77, Date.parse("2026-01-02T00:00:00Z") / 1000, { token: "TOKEN", relay: paged.send })).map((e) => e.mediaId)).toEqual([1]);
  });
});

describe("PKCE sign-in, token renewal and list sync", () => {
  afterEach(() => setListSyncDeps(undefined));
  const bytes = (n: number) => Uint8Array.from({ length: n }, (_, i) => i);
  const DAY = 24 * 60 * 60_000;
  const base: Link = { token: "OLD", expiresAt: NOW + 10 * DAY, refreshToken: "R1", refreshBy: NOW + 20 * DAY, userId: 77, userName: "x", scoreFormat: "POINT_10", adult: false };

  test("PKCE sign-in start, code parsing, token exchange and refusal cases", async () => {
    const s = memoryStorage();
    expect(startMalSignIn("p", { storage: s, clientId: "", now: NOW })).toBeNull();
    expect(s.m.size).toBe(0);

    const url = new URL(startMalSignIn("p", { storage: s, clientId: CLIENT, now: NOW, random: bytes })!);
    expect(url.origin + url.pathname).toBe("https://myanimelist.net/v1/oauth2/authorize");
    const q = url.searchParams, kept = JSON.parse(s.getItem(pendingKey("p"))!);
    expect([q.get("response_type"), q.get("client_id"), q.get("code_challenge_method"), q.get("redirect_uri"), q.get("code_challenge"), q.get("state")]).toEqual([
      "code", CLIENT, "plain", MAL_REDIRECT, kept.verifier, kept.state,
    ]);
    expect(kept.verifier).toHaveLength(96);
    expect(kept.verifier).toMatch(/^[A-Za-z0-9._~-]+$/);

    expect(readMalCode(`${MAL_REDIRECT}?code=def50200abc&state=S1`, "S1")).toBe("def50200abc");
    expect(readMalCode("  def50200abcdef  ", "S1")).toBe("def50200abcdef");
    for (const bad of [`${MAL_REDIRECT}?code=def50200abc&state=S2`, "https://example.com/?error=access_denied", "hello there", `${MAL_REDIRECT}?code=<script>&state=S1`]) {
      expect(readMalCode(bad, "S1")).toBeNull();
    }

    expect(readTokens(JSON.stringify({ access_token: "A", refresh_token: "R", expires_in: 2678400 }), NOW)).toEqual({
      token: "A", refreshToken: "R", expiresAt: NOW + 2_678_400_000, refreshBy: NOW + 30 * DAY,
    });
    expect(readTokens(JSON.stringify({ access_token: "A" }), NOW)).toBeNull();
    expect(readTokens("not json", NOW)).toBeNull();

    const forms: [string, string][][] = [], saved = new Map<string | null, Link>();
    const tokenRelay: TokenRelay = async (form) => (forms.push(form), { status: 200, body: JSON.stringify({ access_token: "A", refresh_token: "R", expires_in: 3600 }) });
    const deps: LinkingDeps = {
      now: () => NOW, viewer: async ({ token }) => ({ id: token === "A" ? 77 : 0, name: "Someone", scoreFormat: "POINT_10", adult: false }),
      saveLink: async (sp, l) => void saved.set(sp, l), removeLink: async () => {}, storage: s, changed: () => {}, tokenRelay,
    };
    await expect(linkMal("p", "nothing useful", deps)).rejects.toBeInstanceOf(NotASignIn);
    const link = await linkMal("p", `${MAL_REDIRECT}?code=def50200abc&state=${kept.state}`, deps);
    expect(Object.fromEntries(forms.at(-1)!)).toEqual({ client_id: expect.any(String), grant_type: "authorization_code", code: "def50200abc", code_verifier: kept.verifier, redirect_uri: MAL_REDIRECT });
    expect(link).toMatchObject({ token: "A", refreshToken: "R", userId: 77, userName: "Someone", scoreFormat: "POINT_10" });
    expect(readLink(JSON.stringify(link))).toEqual(link);
    expect(saved.get("p")).toEqual(link);
    expect(s.getItem(pendingKey("p"))).toBeNull();
    await expect(linkMal("p", `${MAL_REDIRECT}?code=def50200abc&state=${kept.state}`, deps)).rejects.toBeInstanceOf(NoPendingSignIn);

    const s2 = memoryStorage();
    startMalSignIn("p", { storage: s2, clientId: CLIENT, now: NOW });
    const refused: TokenRelay = async () => ({ status: 400, body: JSON.stringify({ error: "invalid_grant" }) });
    await expect(finishMalSignIn("p", "def50200abc", { storage: s2, now: NOW, relay: refused })).rejects.toBeInstanceOf(SignedOut);
    await expect(finishMalSignIn("p", "def50200abc", { storage: s2, now: NOW + 31 * 60_000, relay: refused })).rejects.toBeInstanceOf(NoPendingSignIn);
    await expect(finishMalSignIn("q", "def50200abc", { storage: s2, now: NOW, relay: refused })).rejects.toBeInstanceOf(NoPendingSignIn);
  });

  test("keeping the link alive: fresh, concurrent refresh, refused, offline, expired and AniList", async () => {
    const setup = (link: Link | undefined, refresh: ListClient["refresh"]) => {
      let kept = link, refreshes = 0;
      const deps: LiveLinkDeps = {
        now: () => NOW, getLink: async () => kept, saveLink: async (_s, _sp, l) => void (kept = l),
        client: (service) => ({ ...listClient(service), refresh: refresh && (async (l, now) => (refreshes++, refresh(l, now))) }),
      };
      return { deps, kept: () => kept, refreshes: () => refreshes };
    };
    const renewed: ListClient["refresh"] = async (l) => ({ ...l, token: "NEW", expiresAt: NOW + 30 * DAY, refreshToken: "R2" });

    const fresh = setup(base, renewed);
    expect((await liveLink("mal", "p", false, fresh.deps))?.token).toBe("OLD");
    expect(fresh.refreshes()).toBe(0);

    const exp = setup({ ...base, expiresAt: NOW - 1 }, renewed);
    const [a, b] = await Promise.all([liveLink("mal", "p", false, exp.deps), liveLink("mal", "p", false, exp.deps)]);
    expect([a?.token, b?.token, exp.refreshes(), exp.kept()?.refreshToken]).toEqual(["NEW", "NEW", 1, "R2"]);

    const ref = setup({ ...base, expiresAt: NOW + DAY }, async () => Promise.reject(new SignedOut("MyAnimeList")));
    expect(await liveLink("mal", "p", false, ref.deps)).toBeUndefined();
    expect(ref.kept()?.refused).toBe(true);

    const off = setup({ ...base, expiresAt: NOW + DAY }, async () => Promise.reject(new TypeError("down")));
    expect((await liveLink("mal", "p", false, off.deps))?.token).toBe("OLD");
    expect(off.kept()?.refused).toBeUndefined();
    await expect(liveLink("mal", "p", true, off.deps)).rejects.toBeInstanceOf(TypeError);
    expect(off.kept()?.refused).toBeUndefined();

    expect(await liveLink("mal", "p", false, setup({ ...base, expiresAt: NOW - 1, refreshBy: NOW - 1 }, renewed).deps)).toBeUndefined();
    const ani = setup({ ...base, refreshToken: undefined, refreshBy: undefined }, undefined);
    expect((await liveLink("anilist", "p", false, ani.deps))?.token).toBe("OLD");
    expect(await liveLink("anilist", "p", true, ani.deps)).toBeUndefined();
  });

  test("queue mid-send renewal, offline preservation and watched routing per service", async () => {
    const storage = memoryStorage(), tokens: string[] = [];
    let link: Link = { token: "OLD", expiresAt: NOW + 1000, refreshToken: "R", refreshBy: NOW + 1000, userId: 77, userName: "", scoreFormat: "POINT_10", adult: false };
    const d: QueueDeps = {
      storage, liveLink: async (_s, r) => (r ? (link = { ...link, token: "NEW" }) : link), saveLink: async (_s, l) => void (link = l),
      client: {
        name: "MyAnimeList", entryFor: async () => null, deleteEntry: async () => {},
        saveEntry: async (_m, _c, c) => { tokens.push(c.token); if (c.token === "OLD") throw new SignedOut("MyAnimeList"); return {} as ListEntry; },
      },
    };
    enqueue("mal", "p", { kind: "set", mediaId: 21, change: { score: 8 } }, storage);
    expect(await flush("mal", "p", d)).toBe("done");
    expect(tokens).toEqual(["OLD", "NEW"]);
    expect(pendingOps("mal", "p", storage)).toEqual([]);
    expect(link.refused).toBeUndefined();

    d.liveLink = async (_s, r) => (r ? Promise.reject(new TypeError("down")) : { ...link, token: "OLD" });
    enqueue("mal", "p", { kind: "set", mediaId: 21, change: { score: 9 } }, storage);
    expect(await flush("mal", "p", d)).toBe("offline");
    expect(pendingOps("mal", "p", storage)).toHaveLength(1);
    expect(link.refused).toBeUndefined();

    const s2 = memoryStorage();
    setListSyncDeps({
      storage: s2, getLink: async (svc) => (svc === "mal" ? { token: "TOKEN", expiresAt: NOW + 1000, userId: 7, userName: "", scoreFormat: "POINT_10", adult: false } : undefined),
      liveLink: async () => undefined,
      listEpisode: (v) => (v === "kitsu:3:2" ? { anilist: 5, mal: 21, episode: 2, total: 12 } : v === "kitsu:4:1" ? { anilist: 6, episode: 1, total: 1 } : undefined),
      flush: async () => "done", changedSince: async () => [],
    });
    setListSpace("p");
    await syncList();
    await noteWatched(["kitsu:3:2", "kitsu:4:1"]);
    expect(pendingOps("mal", "p", s2)).toEqual([{ kind: "watched", mediaId: 21, episode: 2, total: 12 }]);
    expect(pendingOps("anilist", "p", s2)).toEqual([]);
  });
});
