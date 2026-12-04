import "./storageStub";
import { describe, expect, test } from "bun:test";
import { trakt, TraktError, traktOffline, traktReady, TraktSignedOut, type TraktCaller } from "../src/lib/trakt/api";
import { readTraktLink, type TraktLink } from "../src/lib/trakt/link";
import { linkTrakt, liveTraktLink, traktLinkState, unlinkTrakt, type TraktLinkDeps } from "../src/lib/trakt/linking";
import {
  pollDeviceSignIn, readDeviceCode, readTokens, refreshTrakt, startDeviceSignIn, traktViewer, waitForDeviceSignIn, type DeviceCode,
} from "../src/lib/trakt/signIn";
import { freeLimiter, mockServer, type AskedReq, type MockAnswer } from "./helpers/stubs";
import { testTrackerLinkContract } from "./helpers/trackerLinkSuite";

const NOW = 1_800_000_000_000;
const CLIENT = "0123456789abcdef".repeat(4);
const link: TraktLink = { token: "TOKEN", refreshToken: "REFRESH", expiresAt: NOW + 6 * 86_400_000, slug: "someone", name: "Someone" };

function server(answer: (req: AskedReq) => MockAnswer) {
  const s = mockServer(answer, NOW);
  const caller: TraktCaller = { fetch: s.fetch, clientId: CLIENT, limiter: freeLimiter() };
  return { ...s, caller };
}

function deps(over: Partial<TraktLinkDeps> = {}) {
  const store = new Map<string, TraktLink>();
  const events: string[] = [];
  const d: TraktLinkDeps = {
    now: () => NOW,
    getLink: async (space) => store.get(space ?? "local"),
    saveLink: async (space, l) => void store.set(space ?? "local", l),
    removeLink: async (space) => void store.delete(space ?? "local"),
    refresh: async (l) => ({ ...l, token: `${l.token}+`, refreshToken: `${l.refreshToken}+`, expiresAt: NOW + 7 * 86_400_000 }),
    viewer: async () => ({ slug: "someone", name: "Someone" }),
    revoke: async (token) => void events.push(`revoke ${token}`),
    changed: (space, linked) => void events.push(`${linked ? "linked" : "unlinked"} ${space}`),
    ...over,
  };
  return { d, store, events };
}

testTrackerLinkContract({
  name: "Trakt", now: NOW, clientId: CLIENT, badClients: ["", "abc"],
  ready: traktReady, readTokens, readLink: readTraktLink, linkState: traktLinkState,
  sampleLink: link, sampleTokens: { token: "T", refreshToken: "R", expiresAt: NOW + 1 },
  expectedLinked: { token: "T", refreshToken: "R", expiresAt: NOW + 1, slug: "someone", name: "Someone" },
  expectedRevoke: "revoke TOKEN", signedOutError: () => new TraktSignedOut(),
  makeDeps: deps, liveLink: liveTraktLink, link: linkTrakt, unlink: unlinkTrakt, refreshTokenUpdated: true,
});

describe("requests", () => {
  test("carry Trakt's headers, the token only when signed in", async () => {
    const { asked, caller } = server(() => ({ status: 200, body: { ok: true } }));
    expect(await trakt("GET", "/users/settings", undefined, { ...caller, token: "TOKEN" })).toEqual({ ok: true });
    expect(asked[0].url).toBe("https://api.trakt.tv/users/settings");
    expect(asked[0].headers).toEqual({
      "Content-Type": "application/json", "trakt-api-version": "2", "trakt-api-key": CLIENT, Authorization: "Bearer TOKEN",
    });
    await trakt("POST", "/oauth/device/code", { client_id: CLIENT }, caller);
    expect(asked[1].headers.Authorization).toBeUndefined();
    expect(asked[1].body).toEqual({ client_id: CLIENT });
  });

  test("a 401 signs out, other failures say their status", async () => {
    const { caller } = server((req) => (req.url.endsWith("/a") ? { status: 401 } : { status: 420, body: { error: "limit" } }));
    await expect(trakt("GET", "/a", undefined, caller)).rejects.toBeInstanceOf(TraktSignedOut);
    const e = await trakt("POST", "/b", {}, caller).catch((x) => x);
    expect(e).toBeInstanceOf(TraktError);
    expect(e.status).toBe(420);
    expect(traktOffline(e)).toBe(false);
    expect(traktOffline(new TraktError("busy", 429))).toBe(true);
    expect(traktOffline(new TraktError("down", 503))).toBe(true);
    expect(traktOffline(new TypeError("network"))).toBe(true);
  });
});

describe("the device code", () => {
  const answer = { device_code: "DEVICE", user_code: "5055CC52", verification_url: "https://trakt.tv/activate", expires_in: 600, interval: 5 };
  const code: DeviceCode = { deviceCode: "DEVICE", userCode: "5055CC52", verificationUrl: "https://trakt.tv/activate", expiresAt: NOW + 600_000, interval: 5000 };

  test("is read with its wait and life, and only Trakt's page is shown", () => {
    expect(readDeviceCode(answer, NOW)).toEqual(code);
    expect(readDeviceCode({ ...answer, verification_url: "https://example.com/activate" }, NOW)?.verificationUrl).toBe("https://trakt.tv/activate");
    expect(readDeviceCode({ ...answer, verification_url: "https://trakt.tv.example.com/x" }, NOW)?.verificationUrl).toBe("https://trakt.tv/activate");
    expect(readDeviceCode({ ...answer, interval: 0 }, NOW)?.interval).toBe(1000);
    expect(readDeviceCode({ ...answer, interval: 999 }, NOW)?.interval).toBe(30_000);
    expect(readDeviceCode({ ...answer, user_code: "<b>x</b>" }, NOW)).toBeUndefined();
    expect(readDeviceCode({ user_code: "ABCD1234" }, NOW)).toBeUndefined();
    expect(readDeviceCode({ ...answer, expires_in: 1e12 }, NOW)?.expiresAt).toBe(NOW + 1_800_000);
  });

  test("is asked for with the client id only, no secret", async () => {
    const { asked, caller } = server(() => ({ status: 200, body: answer }));
    expect((await startDeviceSignIn({ ...caller, now: NOW })).userCode).toBe("5055CC52");
    expect(asked[0].url).toBe("https://api.trakt.tv/oauth/device/code");
    expect(asked[0].body).toEqual({ client_id: CLIENT });
  });

  test("each poll says where the sign-in is, as Trakt's status says", async () => {
    for (const [status, state] of [[400, "waiting"], [404, "invalid"], [409, "used"], [410, "expired"], [418, "denied"], [429, "waiting"], [502, "waiting"]] as const) {
      expect((await pollDeviceSignIn(code, { ...server(() => ({ status })).caller, now: NOW })).state).toBe(state);
    }
    const { asked, caller } = server(() => ({ status: 200, body: { access_token: "TOKEN", refresh_token: "REFRESH", expires_in: 604800, created_at: 1 } }));
    expect(await pollDeviceSignIn(code, { ...caller, now: NOW })).toEqual({
      state: "allowed", tokens: { token: "TOKEN", refreshToken: "REFRESH", expiresAt: NOW + 604_800_000 },
    });
    expect(asked[0].body).toEqual({ code: "DEVICE", client_id: CLIENT });
    expect((await pollDeviceSignIn(code, { ...caller, now: code.expiresAt })).state).toBe("expired");
  });

  test("polling waits its interval, longer when asked, and goes on through network failures", async () => {
    let n = 0;
    const answers = [{ status: 400 }, { status: 429 }, null, { status: 400 }, { status: 200, body: { access_token: "T", refresh_token: "R" } }];
    const { caller } = server(() => { const a = answers[n++]; if (!a) throw new TypeError("network"); return a; });
    const waits: number[] = [];
    expect((await waitForDeviceSignIn(code, { ...caller, now: () => NOW, sleep: async (ms) => void waits.push(ms) })).state).toBe("allowed");
    expect(waits).toEqual([5000, 5000, 10_000, 10_000, 10_000]);
  });

  test("polling stops when the code is declined or the user closes it", async () => {
    expect((await waitForDeviceSignIn(code, { ...server(() => ({ status: 418 })).caller, now: () => NOW, sleep: async () => {} })).state).toBe("denied");
    const stop = new AbortController();
    const sleep = async () => void stop.abort(new DOMException("closed", "AbortError"));
    await expect(waitForDeviceSignIn(code, { ...server(() => ({ status: 400 })).caller, signal: stop.signal, now: () => NOW, sleep })).rejects.toThrow("closed");
  });
});

describe("tokens, viewer and refresh", () => {
  test("tokens without both halves aren't a sign-in; the life counts from our clock", () => {
    expect(readTokens({ access_token: "T" }, NOW)).toBeUndefined();
    expect(readTokens({ access_token: "T", refresh_token: "R" }, NOW)?.expiresAt).toBe(NOW + 7 * 86_400_000);
  });

  test("who signed in comes from the user's settings", async () => {
    const { caller } = server(() => ({ status: 200, body: { user: { username: "someone", name: "Some One", ids: { slug: "some-one" } } } }));
    expect(await traktViewer({ ...caller, token: "TOKEN" })).toEqual({ slug: "some-one", name: "Some One" });
    const nameless = server(() => ({ status: 200, body: { user: { username: "someone", ids: { slug: "someone" } } } }));
    expect(await traktViewer({ ...nameless.caller, token: "TOKEN" })).toEqual({ slug: "someone", name: "someone" });
  });

  test("a refresh sends the refresh token once and keeps the account; a refused one signs out", async () => {
    const { asked, caller } = server(() => ({ status: 200, body: { access_token: "T2", refresh_token: "R2", expires_in: 604800 } }));
    expect(await refreshTrakt(link, { ...caller, now: NOW })).toEqual({ ...link, token: "T2", refreshToken: "R2", expiresAt: NOW + 604_800_000 });
    expect(asked[0].url).toBe("https://api.trakt.tv/oauth/token");
    expect(asked[0].body).toEqual({ refresh_token: "REFRESH", client_id: CLIENT, grant_type: "refresh_token" });
    await expect(refreshTrakt(link, server(() => ({ status: 400, body: { error: "invalid_grant" } })).caller)).rejects.toBeInstanceOf(TraktSignedOut);
    await expect(refreshTrakt(link, server(() => ({ status: 503 })).caller)).rejects.toBeInstanceOf(TraktError);
  });
});
