import "./storageStub";
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { Profile, ProfileLock } from "../src/lib/account/backend";
import { hashPin } from "../src/lib/account/pin";
import { guardEnter, guardLockChange, guardManage, setNewPin, type GuardContext } from "../src/lib/account/profileGuard";
import { checkPin, endUnlocks, manageGranted, setPinAsker, takeEnterGrant, type PinAnswer, type PinRequest } from "../src/lib/account/unlock";

const HASH = await hashPin("4321", { iterations: 1000 });
const p = (id: string, lock: Partial<ProfileLock> = {}): Profile => ({ id, name: id, avatar: "fox", position: 0, lock: { pin: null, viewingLimit: null, hideUnrated: false, ...lock } }) as Profile;
const parent = p("parent", { pin: HASH }), kid = p("kid", { viewingLimit: 9 });

let asked: PinRequest[] = [], answers: PinAnswer[] = [], locks: [string, Partial<ProfileLock>][] = [], undo: () => void;
beforeEach(() => {
  asked = []; answers = []; locks = []; endUnlocks();
  undo = setPinAsker(async (r) => (asked.push(r), answers.shift() ?? null));
});
afterEach(() => { undo(); localStorage.removeItem("polar.pinTries"); });

const ctx = (actor: Profile | null, profiles = [parent, kid]): GuardContext => ({
  actor, profiles,
  reauth: { email: "parent@example.com", start: async () => {}, verify: async () => {} },
  setLock: async (id, patch) => void locks.push([id, patch]),
});

test("guardManage caches unlock, rehashes weak PINs, falls back to account, and permits unrestricted profiles", async () => {
  answers = [{ profile: "parent", pin: "4321" }];
  expect(await guardManage(ctx(kid))).toBe(true);
  expect(asked).toHaveLength(1);
  expect(asked[0]).toMatchObject({ kind: "check", profiles: [parent] });
  expect(manageGranted("kid")).toBe(true);
  expect(await guardManage(ctx(kid))).toBe(true);
  expect(asked).toHaveLength(1);
  for (let i = 0; i < 2000 && !locks.length; i++) await Bun.sleep(1);
  expect(locks[0]?.[0]).toBe("parent");

  endUnlocks(); asked = []; answers = [];
  expect([await guardManage(ctx(kid)), manageGranted("kid")]).toEqual([false, false]);

  answers = [true];
  expect(await guardManage(ctx(kid, [p("other"), kid]))).toBe(true);
  expect(asked.at(-1)).toMatchObject({ kind: "account" });

  asked = [];
  expect([await guardManage(ctx(parent)), asked.length]).toEqual([true, 0]);
});

test("guardEnter, forgot-PIN removal, PIN change hashing, and device backoff", async () => {
  answers = [{ profile: "parent", pin: "4321" }];
  expect(await guardEnter(parent, ctx(kid))).toBe(true);
  expect([takeEnterGrant("parent"), takeEnterGrant("parent"), await guardEnter(kid, ctx(parent)), asked.length]).toEqual([true, false, true, 1]);

  asked = []; answers = ["account"];
  expect(await guardEnter(parent, ctx(null))).toBe(true);
  expect(asked[0]).toMatchObject({ kind: "check", forgot: { email: "parent@example.com" } });
  expect(locks).toEqual([["parent", { pin: null }]]);

  asked = []; locks = []; answers = [{ profile: "parent", pin: "4321" }, { pin: "0007" }];
  expect(await guardLockChange(parent, ctx(parent))).toBe(true);
  expect(await setNewPin(parent, ctx(parent))).toBe(true);
  expect(asked[1]).toMatchObject({ kind: "new" });
  const pins = locks.map(([, lock]) => lock.pin).filter((x): x is string => !!x);
  const opens = await Promise.all(pins.map((pin, i) => checkPin({ ...parent, id: `stored-${i}`, lock: { ...parent.lock!, pin } }, "0007")));
  const stored = pins[opens.findIndex((r) => r.ok)];
  expect(stored).toBeDefined();
  expect(stored).not.toContain("0007");

  for (let i = 0; i < 2; i++) expect(await checkPin(parent, "0000", 1000)).toEqual({ ok: false, wait: 0 });
  expect(await checkPin(parent, "0000", 1000)).toEqual({ ok: false, wait: 30_000 });
  expect(await checkPin(parent, "4321", 2000)).toEqual({ ok: false, wait: 29_000 });
  expect(await checkPin(parent, "4321", 40_000)).toEqual({ ok: true });
  expect(await checkPin(parent, "0000", 40_000)).toEqual({ ok: false, wait: 0 });
});
