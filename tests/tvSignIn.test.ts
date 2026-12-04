import { describe, expect, test } from "bun:test";
import { deviceLabel, formatTvCode, isTvCode, TV_POLL_MS, waitForApproval, type TvClaim } from "../src/lib/account/tvSignIn";
import { hasTvCode, offerTvCode, takeTvCode } from "../src/lib/account/tvSignInLink";

describe("TV sign-in client (#133)", () => {
  test("code formatting, QR offer queue, and device labels", () => {
    expect([formatTvCode("hjkm"), formatTvCode("hjkmn"), formatTvCode(" hjkm-npqr "), formatTvCode("HJKMNPQRSTUV")])
      .toEqual(["HJKM", "HJKM-N", "HJKM-NPQR", "HJKM-NPQR"]);
    expect([isTvCode("hjkm npqr"), isTvCode("HJKM-NPQ0"), isTvCode("HJKM-NPQ"), isTvCode("HJKM-NPQRS")]).toEqual([true, false, false, false]);

    takeTvCode();
    offerTvCode("not a code");
    expect(hasTvCode()).toBe(false);
    offerTvCode("HJKMNPQR");
    offerTvCode("hjkm-2345");
    offerTvCode("HJKMNPQ0");
    expect([hasTvCode(), takeTvCode(), takeTvCode()]).toEqual([true, "HJKM2345", null]);

    expect([
      deviceLabel("android", "desktop", true), deviceLabel("ios", "phone", false),
      deviceLabel("android", "tablet", false), deviceLabel("windows", "desktop", false), deviceLabel("macos", "desktop", false),
    ]).toEqual(["Android TV", "iPhone", "Android tablet", "Windows PC", "Mac"]);
  });

  test("waitForApproval handles approval, denial, expiry, offline timeout, and abort", async () => {
    const mk = () => { let t = 1_000_000; return { now: () => t, sleep: async (ms: number) => void (t += ms) }; };
    const req = (expiresAt: number) => ({ code: "HJKMNPQR", poll: "POLL", expiresAt });

    const c1 = mk(), answers: (TvClaim | Error)[] = [{ state: "pending" }, new Error("offline"), { state: "approved", tokenHash: "TOKEN" }], asked: string[] = [];
    let token = "";
    const end1 = await waitForApproval(req(c1.now() + 300_000), {
      ...c1, signal: new AbortController().signal,
      claim: async (p) => { asked.push(p); const a = answers.shift()!; if (a instanceof Error) throw a; return a; },
      onApproved: async (t) => void (token = t),
    });
    expect([end1, token, asked]).toEqual(["approved", "TOKEN", ["POLL", "POLL", "POLL"]]);

    for (const state of ["denied", "expired"] as const) {
      const c = mk();
      let signedIn = false;
      expect(await waitForApproval(req(c.now() + 300_000), { ...c, signal: new AbortController().signal, claim: async () => ({ state }), onApproved: async () => void (signedIn = true) })).toBe(state);
      expect(signedIn).toBe(false);
    }

    const c2 = mk(), start = c2.now();
    expect(await waitForApproval(req(start + 300_000), { ...c2, signal: new AbortController().signal, claim: async () => Promise.reject(new Error("offline")), onApproved: async () => {} })).toBe("expired");
    expect(c2.now() - start).toBeLessThanOrEqual(300_000 + 3 * TV_POLL_MS);

    const c3 = mk(), stop = new AbortController();
    let count = 0;
    expect(await waitForApproval(req(c3.now() + 300_000), {
      ...c3, signal: stop.signal,
      claim: async () => { if (++count === 2) stop.abort(); return { state: "pending" }; },
      onApproved: async () => {},
    })).toBe("stopped");
    expect(count).toBe(2);
  });
});
