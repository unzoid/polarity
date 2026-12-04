import "./storageStub";
import { afterEach, beforeEach, expect, test } from "bun:test";
import { SignedOut, type Viewer } from "../src/lib/lists/entry";
import { changeEntry, fitScore, linkAniList, linkState, NotASignIn, removeEntry, scoreScale, unlinkList, type LinkingDeps } from "../src/lib/lists/linking";
import type { Link } from "../src/lib/lists/linkStore";
import { entriesKey, keepEntry, seenEntry, setListSyncDeps } from "../src/lib/lists/listSync";
import { enqueue, pendingOps, queueKey } from "../src/lib/lists/queue";

const b64 = (o: object) => btoa(JSON.stringify(o)).replace(/=+$/, "").replace(/\+/g, "-").replace(/\//g, "_");
const jwt = (claims: object) => `${b64({ alg: "RS256", typ: "JWT" })}.${b64(claims)}.c2lnbmF0dXJlc2lnbmF0dXJl`;
const NOW = 1_800_000_000_000;
const who: Viewer = { id: 7, name: "Someone", scoreFormat: "POINT_5", adult: false };

function deps(over: Partial<LinkingDeps> = {}) {
  const links = new Map<string | null, Link>(), changed: (string | null)[] = [];
  const d: LinkingDeps = {
    now: () => NOW, viewer: async () => who,
    saveLink: async (s, l) => void links.set(s, l), removeLink: async (s) => void links.delete(s),
    storage: localStorage, changed: (s) => void changed.push(s), ...over,
  };
  return { d, links, changed };
}

beforeEach(() => {
  setListSyncDeps({ storage: localStorage, getLink: async () => undefined, liveLink: async () => undefined, listEpisode: () => undefined, flush: async () => "empty", changedSince: async () => [] });
});
afterEach(() => {
  for (const s of ["p", "q"]) for (const svc of ["anilist", "mal"] as const) {
    localStorage.removeItem(queueKey(svc, s));
    localStorage.removeItem(entriesKey(svc, s));
  }
  setListSyncDeps(undefined);
});

test("linkAniList, unlinkList, and rejection cases", async () => {
  const t = deps(), token = jwt({ exp: NOW / 1000 + 3600 });
  const link = await linkAniList("p", `  ${token} `, t.d);
  expect(link).toEqual({ token, expiresAt: NOW + 3600_000, userId: 7, userName: "Someone", scoreFormat: "POINT_5", adult: false });
  expect([t.links.get("p"), t.changed]).toEqual([link, ["p"]]);

  const bad = deps({ viewer: async () => Promise.reject(new SignedOut()) });
  await expect(linkAniList("p", "not a code", bad.d)).rejects.toBeInstanceOf(NotASignIn);
  await expect(linkAniList("p", jwt({ exp: NOW / 1000 + 60 }), bad.d)).rejects.toBeInstanceOf(SignedOut);
  expect([bad.links.size, bad.changed]).toEqual([0, []]);

  enqueue("anilist", "p", { kind: "watched", mediaId: 5, episode: 1, total: 12 });
  enqueue("anilist", "q", { kind: "watched", mediaId: 5, episode: 1, total: 12 });
  keepEntry("anilist", "p", { id: 1, mediaId: 5, status: "CURRENT", progress: 1, score: 0, repeat: 0, updatedAt: 1 });
  await unlinkList("anilist", "p", t.d);
  expect([t.links.has("p"), pendingOps("anilist", "p"), pendingOps("anilist", "q").length, seenEntry("anilist", 5, "p"), t.changed]).toEqual([false, [], 1, undefined, ["p", "p"]]);
});

test("changeEntry, removeEntry, linkState, scoreScale, and fitScore", () => {
  const added = changeEntry("anilist", "p", 5, null, { status: "PLANNING" }, NOW);
  expect(added).toMatchObject({ mediaId: 5, status: "PLANNING", progress: 0, score: 0 });
  const scored = changeEntry("anilist", "p", 5, added, { score: 4 }, NOW);
  expect(scored).toMatchObject({ status: "PLANNING", score: 4 });
  expect(seenEntry("anilist", 5, "p")).toEqual(scored);
  expect(pendingOps("anilist", "p")).toEqual([{ kind: "set", mediaId: 5, change: { status: "PLANNING", score: 4 } }]);
  changeEntry("anilist", "p", 6, null, { score: 2 }, NOW);
  expect(pendingOps("anilist", "p").at(-1)).toEqual({ kind: "set", mediaId: 6, change: { status: "PLANNING", score: 2 } });
  removeEntry("anilist", "p", 5);
  expect(seenEntry("anilist", 5, "p")).toBeUndefined();
  expect(pendingOps("anilist", "p").at(-1)).toEqual({ kind: "remove", mediaId: 5 });

  const link: Link = { token: "TOKEN", expiresAt: NOW + 1, userId: 1, userName: "", scoreFormat: "POINT_10", adult: false };
  expect([linkState(undefined, NOW), linkState(link, NOW), linkState({ ...link, expiresAt: NOW }, NOW), linkState({ ...link, refused: true }, NOW)])
    .toEqual(["none", "linked", "expired", "refused"]);

  expect(scoreScale("POINT_100")).toEqual({ max: 100, step: 1 });
  expect([scoreScale("POINT_3").labels?.length, scoreScale("POINT_5").labels?.length]).toEqual([3, 5]);
  expect(scoreScale("anything else")).toEqual({ max: 10, step: 1 });
  expect([
    fitScore(7.46, scoreScale("POINT_10_DECIMAL")), fitScore(7.6, scoreScale("POINT_10")),
    fitScore(140, scoreScale("POINT_100")), fitScore(-3, scoreScale("POINT_10")), fitScore(Number("x"), scoreScale("POINT_10")),
  ]).toEqual([7.5, 8, 100, 0, null]);
});
