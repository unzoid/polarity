import { describe, expect, test } from "bun:test";

export interface TrackerLinkContract<L extends { token: string; refreshToken: string; expiresAt: number; refused?: boolean }, T, D> {
  name: string;
  now: number;
  clientId: string;
  badClients: string[];
  ready: (id: string) => boolean;
  readTokens: (raw: unknown, now: number) => { expiresAt: number } | undefined;
  readLink: (raw: string | null) => L | undefined;
  linkState: (link: L | undefined) => string;
  sampleLink: L;
  sampleTokens: T;
  expectedLinked: L;
  expectedRevoke: string;
  signedOutError: () => Error;
  makeDeps: (over?: Partial<D>) => { d: D; store: Map<string, L>; events: string[] };
  liveLink: (space: string, force: boolean, d: D) => Promise<L | undefined>;
  link: (space: string, tokens: T, d: D) => Promise<L>;
  unlink: (space: string, d: D) => Promise<void>;
  refreshTokenUpdated?: boolean;
}

/** Shared OAuth device-link lifecycle tests for Trakt and Simkl. */
export function testTrackerLinkContract<L extends { token: string; refreshToken: string; expiresAt: number; refused?: boolean }, T, D>(
  c: TrackerLinkContract<L, T, D>,
) {
  test("a build without a client id has no sign-in", () => {
    for (const bad of c.badClients) expect(c.ready(bad)).toBe(false);
    expect(c.ready(c.clientId)).toBe(true);
  });

  test("tokens that couldn't go into a header aren't a sign-in; the life stays between a minute and a year", () => {
    expect(c.readTokens({ access_token: "T\r\nX: y", refresh_token: "R" }, c.now)).toBeUndefined();
    expect(c.readTokens({ access_token: "T", refresh_token: "R R" }, c.now)).toBeUndefined();
    expect(c.readTokens({ access_token: "T".repeat(4097), refresh_token: "R" }, c.now)).toBeUndefined();
    expect(c.readTokens({ access_token: "T", refresh_token: "R", expires_in: -5 }, c.now)?.expiresAt).toBe(c.now + 60_000);
    expect(c.readTokens({ access_token: "T", refresh_token: "R", expires_in: 1e12 }, c.now)?.expiresAt).toBe(c.now + 365 * 86_400_000);
  });

  test("a stored link is read back only when whole", () => {
    expect(c.readLink(JSON.stringify(c.sampleLink))).toEqual(c.sampleLink);
    expect(c.readLink(JSON.stringify({ ...c.sampleLink, refused: true }))?.refused).toBe(true);
    expect(c.readLink(JSON.stringify({ ...c.sampleLink, refreshToken: undefined }))).toBeUndefined();
    expect(c.readLink("{")).toBeUndefined();
    expect(c.readLink(null)).toBeUndefined();
    expect(c.linkState(undefined)).toBe("none");
    expect(c.linkState(c.sampleLink)).toBe("linked");
    expect(c.linkState({ ...c.sampleLink, refused: true })).toBe("refused");
  });

  describe("keeping the link usable", () => {
    test("a link with days left is used as it is", async () => {
      const { d, store } = c.makeDeps();
      store.set("p", c.sampleLink);
      expect(await c.liveLink("p", false, d)).toEqual(c.sampleLink);
    });

    test("one running out within a day is refreshed first and kept", async () => {
      const { d, store } = c.makeDeps();
      store.set("p", { ...c.sampleLink, expiresAt: c.now + 3_600_000 });
      const fresh = await c.liveLink("p", false, d);
      expect(fresh?.token).toBe("TOKEN+");
      expect(store.get("p")?.token).toBe("TOKEN+");
      if (c.refreshTokenUpdated) expect(store.get("p")?.refreshToken).toBe("REFRESH+");
    });

    test("two lookups at once refresh once: the second gets the new link", async () => {
      let refreshes = 0;
      const { d, store } = c.makeDeps({
        refresh: async (l: L) => (refreshes++, { ...l, token: "NEW", expiresAt: c.now + 7 * 86_400_000 }),
      } as Partial<D>);
      store.set("p", { ...c.sampleLink, expiresAt: c.now + 1000 });
      const [a, b] = await Promise.all([c.liveLink("p", false, d), c.liveLink("p", false, d)]);
      expect(refreshes).toBe(1);
      expect([a?.token, b?.token]).toEqual(["NEW", "NEW"]);
    });

    test("a refused refresh marks the link refused and says so", async () => {
      const { d, store, events } = c.makeDeps({
        refresh: async () => { throw c.signedOutError(); },
      } as Partial<D>);
      store.set("p", { ...c.sampleLink, expiresAt: c.now + 1000 });
      expect(await c.liveLink("p", false, d)).toBeUndefined();
      expect(store.get("p")?.refused).toBe(true);
      expect(events).toEqual(["linked p"]);
      expect(await c.liveLink("p", false, d)).toBeUndefined();
    });

    test(`${c.name} out of reach: the token in hand while it works, else the failure`, async () => {
      const { d, store } = c.makeDeps({
        refresh: async () => { throw new TypeError("network"); },
      } as Partial<D>);
      store.set("p", { ...c.sampleLink, expiresAt: c.now + 1000 });
      expect((await c.liveLink("p", false, d))?.token).toBe("TOKEN");
      await expect(c.liveLink("p", true, d)).rejects.toThrow("network");
      store.set("p", { ...c.sampleLink, expiresAt: c.now - 1 });
      await expect(c.liveLink("p", false, d)).rejects.toThrow("network");
    });
  });

  describe("linking and unlinking", () => {
    test("linking keeps who signed in with the tokens", async () => {
      const { d, store, events } = c.makeDeps();
      const made = await c.link("p", c.sampleTokens, d);
      expect(made).toEqual(c.expectedLinked);
      expect(store.get("p")).toEqual(made);
      expect(events).toEqual(["linked p"]);
    });

    test(`unlinking removes the link, tells the hooks, then revokes at ${c.name}`, async () => {
      const { d, store, events } = c.makeDeps();
      store.set("p", c.sampleLink);
      await c.unlink("p", d);
      expect(store.has("p")).toBe(false);
      expect(events).toEqual(["unlinked p", c.expectedRevoke]);
    });

    test(`unlinking still works when ${c.name} can't be reached`, async () => {
      const { d, store, events } = c.makeDeps({
        revoke: async () => { throw new TypeError("network"); },
      } as Partial<D>);
      store.set("p", c.sampleLink);
      await c.unlink("p", d);
      expect(store.has("p")).toBe(false);
      expect(events).toEqual(["unlinked p"]);
    });
  });
}
