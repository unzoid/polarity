import { beforeEach, expect, test } from "bun:test";
import { settle } from "./helpers/stubs";
import { createFriends, CHANGED_SETTLE_MS, INVITE_MS, INVITES_MAX, TRACK_MS } from "../src/lib/friends/friends";
import type { AccountBackend, FriendEntry, FriendPresence, FriendSettings, FriendsHandlers } from "../src/lib/account/backend";

const ME = "00000000-0000-4000-8000-000000000001";
const OTHER_PROFILE = "00000000-0000-4000-8000-000000000002";
const SAM = "00000000-0000-4000-8000-00000000005a";
const ALEX = "00000000-0000-4000-8000-0000000000a1";
const watching = { type: "movie" as const, metaId: "tt0000001", title: "The Lantern and the Key" };
const ALL_ON: FriendSettings = { code: "ABCD2345", online: true, watching: true, join: true };

let now = 0;
let timers: { at: number; fn: () => void; live: boolean }[] = [];
const advance = async (ms: number) => {
  const end = now + ms;
  for (;;) {
    const next = timers.filter((t) => t.live && t.at <= end).sort((a, b) => a.at - b.at)[0];
    if (!next) break;
    now = next.at;
    next.live = false;
    next.fn();
    await settle();
  }
  now = end;
};

let settings: Record<string, FriendSettings | null>;
let fresh: Set<string>;
let list: FriendEntry[];
let tracked: (FriendPresence | null)[];
let followed: string[][];
let calls: string[];
let handlers: FriendsHandlers | null;
let closed: number;

const server: AccountBackend["friends"] = {
  settings: async (p) => settings[p] ?? null,
  on: async (p) => (fresh.delete(p), (settings[p] ??= { code: "ABCD2345", online: true, watching: false, join: true })),
  defaultOn: async (p) => {
    calls.push(`defaultOn ${p}`);
    return fresh.delete(p) ? (settings[p] ??= { code: "ABCD2345", online: true, watching: false, join: true }) : null;
  },
  off: async (p) => { calls.push(`off ${p}`); fresh.delete(p); settings[p] = null; },
  resetCode: async () => "WXYZ6789",
  setPrivacy: async (p, v) => { calls.push(`privacy ${JSON.stringify(v)}`); settings[p] = { ...settings[p]!, ...v }; },
  list: async () => list.map((e) => ({ ...e })),
  request: async (_p, code) => (calls.push(`request ${code}`), "sent"),
  respond: async (_p, id, accept) => void calls.push(`respond ${id} ${accept}`),
  remove: async (_p, id) => void calls.push(`remove ${id}`),
  block: async (_p, id) => void calls.push(`block ${id}`),
  unblock: async (_p, id) => void calls.push(`unblock ${id}`),
  invite: async (_p, id, party) => void calls.push(`invite ${id} ${party}`),
  connect(_p, h) {
    handlers = h;
    return { track: (p) => void tracked.push(p), follow: (ids) => void followed.push(ids), close: () => void (closed += 1) };
  },
};

const make = () =>
  createFriends({
    friends: () => server,
    now: () => now,
    after: (fn, ms) => { const t = { at: now + ms, fn, live: true }; timers.push(t); return () => void (t.live = false); },
  });

async function startOn() {
  settings[ME] = { ...ALL_ON };
  const f = make();
  f.start(ME);
  await settle();
  await settle();
  return f;
}

beforeEach(() => {
  now = 1_000_000;
  timers = [];
  settings = {};
  fresh = new Set();
  list = [
    { id: SAM, name: "Sam", avatar: "lagoon", state: "accepted", incoming: false },
    { id: ALEX, name: "Alex", avatar: "coral", state: "pending", incoming: true },
  ];
  tracked = [];
  followed = [];
  calls = [];
  handlers = null;
  closed = 0;
});

test("off until the profile turns it on: nothing shown, nobody listened to", async () => {
  const f = make();
  f.start(ME);
  await settle();
  expect(f.get()).toMatchObject({ profileId: ME, checked: true, settings: null });
  expect(handlers).toBeNull();
  expect(tracked).toEqual([]);
  await f.refresh();
  expect(f.get().entries).toEqual([]);
});

test("a profile that never chose gets Friends on: online and joinable, what's on hidden (#428)", async () => {
  fresh.add(ME);
  const f = make();
  f.start(ME);
  await settle();
  await settle();
  expect(f.get()).toMatchObject({ checked: true, settings: { code: "ABCD2345", online: true, watching: false, join: true } });
  expect(handlers).not.toBeNull();
  expect(followed.at(-1)).toEqual([SAM]);
});

test("a profile that turned Friends off keeps it off on its next start (#428)", async () => {
  fresh.add(ME);
  const first = make();
  first.start(ME);
  await settle();
  await settle();
  await first.setOn(false);
  const next = make();
  next.start(ME);
  await settle();
  await settle();
  expect(next.get()).toMatchObject({ checked: true, settings: null });
  expect(calls.filter((c) => c.startsWith("defaultOn"))).toEqual([`defaultOn ${ME}`, `defaultOn ${ME}`]);
});

test("a profile left before its settings came back isn't turned on (#428)", async () => {
  fresh.add(ME);
  const f = make();
  f.start(ME);
  f.start(OTHER_PROFILE);
  await settle();
  await settle();
  expect(calls).toEqual([`defaultOn ${OTHER_PROFILE}`]);
  expect(fresh.has(ME)).toBe(true);
});

test("turned on: a code, the list, friends listened to, this profile shown", async () => {
  const f = make();
  f.start(ME);
  await settle();
  await f.setOn(true);
  await settle();
  expect(f.get().settings?.code).toBe("ABCD2345");
  expect(f.get().entries.map((e) => e.name)).toEqual(["Sam", "Alex"]);
  expect(followed.at(-1)).toEqual([SAM]);
  expect(tracked).toEqual([{ id: ME, seq: 1 }]);
});

test("on already (another device turned it on): starts by itself", async () => {
  await startOn();
  expect(handlers).not.toBeNull();
  expect(followed.at(-1)).toEqual([SAM]);
});

test("what this profile shows follows its settings, at most once per presence window", async () => {
  const f = await startOn();
  expect(tracked).toEqual([{ id: ME, seq: 1 }]);
  f.setShown({ party: "ABC123", watching });
  expect(tracked).toHaveLength(1);
  await advance(TRACK_MS);
  expect(tracked.at(-1)).toEqual({ id: ME, seq: 2, party: "ABC123", watching });
  await f.setPrivacy({ watching: false });
  await advance(TRACK_MS);
  expect(tracked.at(-1)).toEqual({ id: ME, seq: 3, party: "ABC123" });
  expect(calls).toContain(`privacy ${JSON.stringify({ online: true, watching: false, join: true })}`);
  await f.setPrivacy({ online: false });
  await advance(TRACK_MS);
  expect(tracked.at(-1)).toBeNull();
  const n = tracked.length;
  f.setShown({ party: "ABC123", watching });
  await advance(TRACK_MS * 2);
  expect(tracked).toHaveLength(n);
});

test("a setting the server refuses goes back to what it was", async () => {
  const f = await startOn();
  const orig = server.setPrivacy;
  server.setPrivacy = async () => { throw new Error("offline"); };
  try {
    await expect(f.setPrivacy({ watching: false })).rejects.toThrow("offline");
    expect(f.get().settings?.watching).toBe(true);
  } finally {
    server.setPrivacy = orig;
  }
});

test("friends' presence: only accepted friends, gone when they go offline", async () => {
  const f = await startOn();
  handlers!.onPresence(SAM, { id: SAM, seq: 1, party: "SAMPTY" });
  handlers!.onPresence(ALEX, { id: ALEX, seq: 1 });
  expect(Object.keys(f.get().presence)).toEqual([SAM]);
  handlers!.onPresence(SAM, null);
  expect(f.get().presence).toEqual({});
});

test("invites: from friends only, once each, not into the party already joined, and they expire", async () => {
  const f = await startOn();
  handlers!.onInvite({ from: ALEX, party: "ALXPTY" });
  expect(f.get().invites).toEqual([]);
  handlers!.onInvite({ from: SAM, party: "SAMPTY" });
  handlers!.onInvite({ from: SAM, party: "SAMPTY" });
  expect(f.get().invites).toMatchObject([{ from: SAM, name: "Sam", party: "SAMPTY" }]);
  f.setShown({ party: "OWNPTY", watching: null });
  handlers!.onInvite({ from: SAM, party: "OWNPTY" });
  expect(f.get().invites).toHaveLength(1);
  for (const p of ["AAA111", "BBB222", "CCC333"]) handlers!.onInvite({ from: SAM, party: p });
  expect(f.get().invites.map((i) => i.party)).toEqual(["AAA111", "BBB222", "CCC333"].slice(-INVITES_MAX));
  await advance(INVITE_MS);
  expect(f.get().invites).toEqual([]);
});

test("a change on the server reads the list again, once for a burst", async () => {
  await startOn();
  const before = followed.length;
  list = [...list.slice(0, 1), { ...list[1], state: "accepted" }];
  handlers!.onChanged();
  handlers!.onChanged();
  await advance(CHANGED_SETTLE_MS);
  await settle();
  expect(followed.length).toBe(before + 1);
  expect(followed.at(-1)).toEqual([SAM, ALEX]);
});

test("adding by code: typed any way, never this profile's own; then the list is read again", async () => {
  const f = await startOn();
  expect(await f.add("wxyz-6789")).toBe("sent");
  expect(calls).toContain("request WXYZ6789");
  await expect(f.add("abcd 2345")).rejects.toThrow("your own friend code");
  await expect(f.add("ABC")).rejects.toThrow("8 letters and numbers");
  await expect(f.invite(SAM)).rejects.toThrow("watch party first");
  f.setShown({ party: "OWNPTY", watching: null });
  await f.invite(SAM);
  expect(calls).toContain(`invite ${SAM} OWNPTY`);
});

test("turned off: the code goes on the server, nothing is shown or listened to any more", async () => {
  const f = await startOn();
  await f.setOn(false);
  expect(calls).toContain(`off ${ME}`);
  expect(closed).toBe(1);
  expect(f.get()).toMatchObject({ settings: null, entries: [], presence: {} });
});

test("another profile starts from nothing: its own settings, none of the last one's friends", async () => {
  const f = await startOn();
  handlers!.onPresence(SAM, { id: SAM, seq: 1 });
  f.start(OTHER_PROFILE);
  expect(closed).toBe(1);
  await settle();
  expect(f.get()).toMatchObject({ profileId: OTHER_PROFILE, settings: null, entries: [], presence: {} });
  handlers!.onPresence(SAM, { id: SAM, seq: 2 });
  expect(f.get().presence).toEqual({});
});
