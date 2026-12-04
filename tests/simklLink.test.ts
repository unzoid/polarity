import "./storageStub";
import { describe, expect, test } from "bun:test";
import { simkl, SimklError, simklOffline, SimklQuota, simklQuotaLow, simklReady, SimklSignedOut, type SimklCaller } from "../src/lib/simkl/api";
import { readSimklLink, type SimklLink } from "../src/lib/simkl/link";
import { linkSimkl, liveSimklLink, SimklReadOnly, simklLinkState, unlinkSimkl, type SimklLinkDeps } from "../src/lib/simkl/linking";
import {
  pollDeviceSignIn, readDeviceCode, readTokens, refreshSimkl, revokeSimkl, simklViewer, startDeviceSignIn, waitForDeviceSignIn, type DeviceCode,
} from "../src/lib/simkl/signIn";
import { freeLimiter, mockServer, type AskedReq, type MockAnswer } from "./helpers/stubs";
import { testTrackerLinkContract } from "./helpers/trackerLinkSuite";

const NOW = 1_800_000_000_000;
const CLIENT = "0123456789abcdef".repeat(4);
const link: SimklLink = { token: "TOKEN", refreshToken: "REFRESH", expiresAt: NOW + 6 * 86_400_000, account: 42, name: "Someone" };
const tokens = { token: "T", refreshToken: "R", expiresAt: NOW + 1, canWrite: true };

function server(answer: (req: AskedReq) => MockAnswer) {
  const s = mockServer(answer, NOW);
  const quota = new SimklQuota();
  const caller: SimklCaller = { fetch: s.fetch, clientId: CLIENT, version: "1.2.3", limiter: freeLimiter(), clock: s.clock, quota };
  return { ...s, caller, quota };
}

function deps(over: Partial<SimklLinkDeps> = {}) {
  const store = new Map<string, SimklLink>();
  const events: string[] = [];
  const d: SimklLinkDeps = {
    now: () => NOW,
    getLink: async (space) => store.get(space ?? "local"),
    saveLink: async (space, l) => void store.set(space ?? "local", l),
    removeLink: async (space) => void store.delete(space ?? "local"),
    refresh: async (l) => ({ ...l, token: `${l.token}+`, expiresAt: NOW + 7 * 86_400_000 }),
    viewer: async () => ({ account: 42, name: "Someone" }),
    revoke: async (token) => void events.push(`revoke ${token}`),
    changed: (space, linked) => void events.push(`${linked ? "linked" : "unlinked"} ${space}`),
    ...over,
  };
  return { d, store, events };
}

testTrackerLinkContract({
  name: "Simkl", now: NOW, clientId: CLIENT, badClients: ["", "a b"],
  ready: simklReady, readTokens, readLink: readSimklLink, linkState: simklLinkState,
  sampleLink: link, sampleTokens: tokens,
  expectedLinked: { token: "T", refreshToken: "R", expiresAt: NOW + 1, account: 42, name: "Someone" },
  expectedRevoke: "revoke REFRESH", signedOutError: () => new SimklSignedOut(),
  makeDeps: deps, liveLink: liveSimklLink, link: linkSimkl, unlink: unlinkSimkl,
});

describe("requests", () => {
  test("carry Simkl's parameters on every call, the token only when signed in", async () => {
    const { asked, caller } = server(() => ({ status: 200, body: { ok: true } }));
    expect(await simkl("GET", "/sync/activities", undefined, { ...caller, token: "TOKEN" })).toEqual({ ok: true });
    const url = asked[0].parsed;
    expect(url.origin + url.pathname).toBe("https://api.simkl.com/sync/activities");
    expect([url.searchParams.get("client_id"), url.searchParams.get("app-name"), url.searchParams.get("app-version")]).toEqual([CLIENT, "polarity", "1.2.3"]);
    expect(asked[0].headers).toEqual({ Authorization: "Bearer TOKEN" });
    await simkl("POST", "/sync/history", { movies: [] }, caller, { date_from: "2026-01-01T00:00:00Z" });
    expect(asked[1].headers).toEqual({ "Content-Type": "application/json" });
    expect(asked[1].body).toEqual({ movies: [] });
    expect(asked[1].parsed.searchParams.get("date_from")).toBe("2026-01-01T00:00:00Z");
  });

  test("a 401 signs out, other failures say their status and Simkl's code", async () => {
    const { caller } = server((req) => (req.parsed.pathname === "/a" ? { status: 401 } : { status: 412, body: { error: "client_id_failed" } }));
    await expect(simkl("GET", "/a", undefined, caller)).rejects.toBeInstanceOf(SimklSignedOut);
    const e = await simkl("POST", "/b", {}, caller).catch((x) => x);
    expect(e).toBeInstanceOf(SimklError);
    expect([e.status, e.code]).toEqual([412, "client_id_failed"]);
    expect(simklOffline(e)).toBe(false);
    expect(simklOffline(new SimklError("busy", 429))).toBe(true);
    expect(simklOffline(new SimklError("down", 503))).toBe(true);
    expect(simklOffline(new TypeError("network"))).toBe(true);
  });

  test("Simkl's per-second limit and write lock are tried again once after a second", async () => {
    const answers: MockAnswer[] = [
      { status: 429, body: { error: "rate_limit" } }, { status: 200, body: 1 },
      { status: 400, body: { error: "RATE_LIMIT" } }, { status: 400, body: { error: "RATE_LIMIT" } },
    ];
    const { asked, slept, caller } = server(() => answers[asked.length - 1]);
    expect(await simkl("GET", "/a", undefined, caller)).toBe(1);
    const e = await simkl("POST", "/b", {}, caller).catch((x) => x);
    expect([e.status, e.code]).toEqual([400, "RATE_LIMIT"]);
    expect(asked.length).toBe(4);
    expect(slept).toEqual([1100, 1100]);
  });

  test("a spent day stops every request until Simkl's Retry-After, without asking Simkl again", async () => {
    const { asked, caller, quota, advance } = server(() => ({ status: 429, body: { error: "user_limit_exceeded" }, headers: { "Retry-After": "600" } }));
    const e = await simkl("GET", "/a", undefined, caller).catch((x) => x);
    expect([e.status, e.code]).toEqual([429, "user_limit_exceeded"]);
    expect(quota.blockedUntil).toBe(NOW + 600_000);
    expect(simklQuotaLow(NOW, quota)).toBe(true);
    await simkl("GET", "/b", undefined, caller).catch(() => {});
    expect(asked.length).toBe(1);
    advance(600_000);
    expect(simklQuotaLow(NOW + 600_000, quota)).toBe(false);
    await simkl("GET", "/c", undefined, caller).catch(() => {});
    expect(asked.length).toBe(2);
  });

  test("requests left today are kept; background work stops near the end", async () => {
    const { caller, quota } = server(() => ({ status: 200, body: {}, headers: { "X-RateLimit-Remaining": "49" } }));
    await simkl("GET", "/a", undefined, caller);
    expect(quota.remaining).toBe(49);
    expect(simklQuotaLow(NOW, quota)).toBe(true);
    expect(simklQuotaLow(NOW, new SimklQuota())).toBe(false);
  });
});

describe("the device code", () => {
  const answer = {
    device_code: "DEVICE", user_code: "BDWP-HQPK", verification_uri: "https://simkl.com/pin",
    verification_uri_complete: "https://simkl.com/pin?user_code=BDWP-HQPK", expires_in: 900, interval: 5,
  };
  const code: DeviceCode = { deviceCode: "DEVICE", userCode: "BDWP-HQPK", verificationUrl: "https://simkl.com/pin", expiresAt: NOW + 900_000, interval: 5000 };

  test("is read with its wait and life, and only Simkl's pages are shown or opened", () => {
    expect(readDeviceCode(answer, NOW)).toEqual({ ...code, completeUrl: "https://simkl.com/pin?user_code=BDWP-HQPK" });
    const other = readDeviceCode({ ...answer, verification_uri: "https://example.com/pin", verification_uri_complete: "https://simkl.com.example.com/pin?user_code=BDWP-HQPK" }, NOW);
    expect(other?.verificationUrl).toBe("https://simkl.com/pin");
    expect(other?.completeUrl).toBeUndefined();
    expect(readDeviceCode({ ...answer, verification_uri_complete: "https://simkl.com/pin?user_code=OTHER-CODE" }, NOW)?.completeUrl).toBeUndefined();
    expect(readDeviceCode({ ...answer, interval: 0 }, NOW)?.interval).toBe(5000);
    expect(readDeviceCode({ ...answer, interval: 999 }, NOW)?.interval).toBe(30_000);
    expect(readDeviceCode({ ...answer, user_code: "<b>x</b>" }, NOW)).toBeUndefined();
    expect(readDeviceCode({ user_code: "ABCD1234" }, NOW)).toBeUndefined();
    expect(readDeviceCode({ ...answer, expires_in: 1e12 }, NOW)?.expiresAt).toBe(NOW + 1_800_000);
  });

  test("is asked for form-encoded with the client id and both scopes, no secret", async () => {
    const { asked, caller } = server(() => ({ status: 200, body: answer }));
    expect((await startDeviceSignIn({ ...caller, now: NOW })).userCode).toBe("BDWP-HQPK");
    expect(asked[0].parsed.pathname).toBe("/oauth2/device");
    expect(asked[0].headers["Content-Type"]).toBe("application/x-www-form-urlencoded");
    expect(asked[0].body).toEqual({ client_id: CLIENT, scope: "media:read media:write" });
    await expect(startDeviceSignIn(server(() => ({ status: 401, body: { error: "invalid_client" } })).caller)).rejects.toBeInstanceOf(SimklError);
  });

  test("each poll says where the sign-in is, as Simkl's error says", async () => {
    for (const [a, state] of [
      [{ status: 400, body: { error: "authorization_pending" } }, "waiting"],
      [{ status: 400, body: { error: "slow_down" } }, "waiting"],
      [{ status: 400, body: { error: "expired_token" } }, "expired"],
      [{ status: 401, body: { error: "invalid_client" } }, "invalid"],
      [{ status: 502 }, "waiting"],
    ] as [MockAnswer, string][]) {
      expect((await pollDeviceSignIn(code, { ...server(() => a).caller, now: NOW })).state).toBe(state as never);
    }
    const { asked, caller } = server(() => ({
      status: 200, body: { access_token: "simkl_at_x", token_type: "Bearer", expires_in: 604800, refresh_token: "simkl_rt_x", scope: "media:read media:write" },
    }));
    expect(await pollDeviceSignIn(code, { ...caller, now: NOW })).toEqual({
      state: "allowed", tokens: { token: "simkl_at_x", refreshToken: "simkl_rt_x", expiresAt: NOW + 604_800_000, canWrite: true },
    });
    expect(asked[0].body).toEqual({ grant_type: "urn:ietf:params:oauth:grant-type:device_code", client_id: CLIENT, device_code: "DEVICE" });
    expect((await pollDeviceSignIn(code, { ...caller, now: code.expiresAt })).state).toBe("expired");
  });

  test("polling waits its interval, 5 s longer on slow_down, and goes on through network failures", async () => {
    let n = 0;
    const answers: (MockAnswer | null)[] = [
      { status: 400, body: { error: "authorization_pending" } }, { status: 400, body: { error: "slow_down" } }, null,
      { status: 400, body: { error: "authorization_pending" } }, { status: 200, body: { access_token: "T", refresh_token: "R", scope: "media:read media:write" } },
    ];
    const { caller } = server(() => { const a = answers[n++]; if (!a) throw new TypeError("network"); return a; });
    const waits: number[] = [];
    expect((await waitForDeviceSignIn(code, { ...caller, now: () => NOW, sleep: async (ms) => void waits.push(ms) })).state).toBe("allowed");
    expect(waits).toEqual([5000, 5000, 10_000, 10_000, 10_000]);
  });

  test("Simkl never says declined: polling stops when the code runs out or the user closes it", async () => {
    let t = NOW;
    const { caller } = server(() => ({ status: 400, body: { error: "authorization_pending" } }));
    expect((await waitForDeviceSignIn(code, { ...caller, now: () => t, sleep: async (ms) => void (t += ms) })).state).toBe("expired");
    const stop = new AbortController();
    const sleep = async () => void stop.abort(new DOMException("closed", "AbortError"));
    await expect(waitForDeviceSignIn(code, { ...caller, signal: stop.signal, now: () => NOW, sleep })).rejects.toThrow("closed");
  });
});

describe("Simkl-specific tokens, viewer, refresh and linking", () => {
  test("tokens say whether Simkl gave write access; the life counts from our clock", () => {
    expect(readTokens({ access_token: "T" }, NOW)).toBeUndefined();
    expect(readTokens({ access_token: "T", refresh_token: "R" }, NOW)).toEqual({ token: "T", refreshToken: "R", expiresAt: NOW + 7 * 86_400_000, canWrite: false });
    expect(readTokens({ access_token: "T", refresh_token: "R", scope: "media:read" }, NOW)?.canWrite).toBe(false);
    expect(readTokens({ access_token: "T", refresh_token: "R", scope: "media:write media:read" }, NOW)?.canWrite).toBe(true);
    expect(readTokens({ access_token: "T" }, NOW, "KEPT")?.refreshToken).toBe("KEPT");
    expect(readSimklLink(JSON.stringify({ ...link, refused: true, watchlist: true }))).toEqual({ ...link, refused: true, watchlist: true });
    expect(readSimklLink(JSON.stringify({ ...link, account: "42" }))).toBeUndefined();
  });

  test("who signed in comes from the user's settings", async () => {
    const { asked, caller } = server(() => ({ status: 200, body: { user: { name: "Some One" }, account: { id: 42, type: "free" } } }));
    expect(await simklViewer({ ...caller, token: "TOKEN" })).toEqual({ account: 42, name: "Some One" });
    expect(asked[0].parsed.pathname).toBe("/users/settings");
    expect(await simklViewer({ ...server(() => ({ status: 200, body: { user: { name: " " }, account: { id: 7 } } })).caller, token: "TOKEN" })).toEqual({ account: 7, name: "Simkl 7" });
    await expect(simklViewer({ ...server(() => ({ status: 200, body: { user: { name: "x" } } })).caller, token: "TOKEN" })).rejects.toBeInstanceOf(SimklError);
  });

  test("a refresh keeps the account and the refresh token; a refused one signs out, a busy one doesn't", async () => {
    const { asked, caller } = server(() => ({ status: 200, body: { access_token: "T2", refresh_token: "REFRESH", expires_in: 604800, scope: "media:read media:write" } }));
    expect(await refreshSimkl(link, { ...caller, now: NOW })).toEqual({ ...link, token: "T2", expiresAt: NOW + 604_800_000 });
    expect(asked[0].parsed.pathname).toBe("/oauth2/token");
    expect(asked[0].body).toEqual({ grant_type: "refresh_token", client_id: CLIENT, refresh_token: "REFRESH" });
    await expect(refreshSimkl(link, server(() => ({ status: 400, body: { error: "invalid_grant" } })).caller)).rejects.toBeInstanceOf(SimklSignedOut);
    await expect(refreshSimkl(link, server(() => ({ status: 400, body: { error: "RATE_LIMIT" } })).caller)).rejects.toBeInstanceOf(SimklError);
    await expect(refreshSimkl(link, server(() => ({ status: 503 })).caller)).rejects.toBeInstanceOf(SimklError);
  });

  test("revoking sends the refresh token and never throws", async () => {
    const { asked, caller } = server(() => ({ status: 200 }));
    await revokeSimkl("REFRESH", caller);
    expect(asked[0].parsed.pathname).toBe("/oauth2/revoke");
    expect(asked[0].body).toEqual({ client_id: CLIENT, token: "REFRESH" });
    await revokeSimkl("REFRESH", server(() => { throw new TypeError("network"); }).caller);
  });

  test("the same account signed in again keeps its watchlist switch; a read-only sign-in is revoked", async () => {
    const { d, store, events } = deps();
    store.set("p", { ...link, watchlist: true });
    expect((await linkSimkl("p", tokens, d)).watchlist).toBe(true);
    store.set("p", { ...link, account: 7, watchlist: true });
    expect((await linkSimkl("p", tokens, d)).watchlist).toBeUndefined();
    const ro = deps();
    await expect(linkSimkl("p", { ...tokens, canWrite: false }, ro.d)).rejects.toBeInstanceOf(SimklReadOnly);
    expect(ro.store.has("p")).toBe(false);
    expect(ro.events).toEqual(["revoke R"]);
    expect(events.length).toBeGreaterThan(0);
  });
});
