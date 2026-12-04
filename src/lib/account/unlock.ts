/** Active profile lock store, short-lived PIN unlock grants, PIN checking, and PIN prompt host registration. */
import { createStore } from "../store";
import type { Profile } from "./backend";
import type { ProfileLock } from "./profileLock";
import { verifyPin } from "./pin";
import { clearTries, recordFailure, triesOf, waitLeft } from "./pinTries";

const activeLock = createStore<ProfileLock | null>(null);
export const setActiveLock = (lock: ProfileLock | null | undefined) => {
  const next = lock ?? null;
  activeLock.set((cur) =>
    next === cur || (next && cur && next.pin === cur.pin && next.viewingLimit === cur.viewingLimit && next.hideUnrated === cur.hideUnrated) ? cur : next,
  );
};
export const [getActiveLock, onActiveLock, useActiveLock] = [activeLock.get, activeLock.subscribe, activeLock.use];

export const MANAGE_UNLOCK_MS = 10 * 60_000;
const ENTER_UNLOCK_MS = 30_000;
let manage: { actor: string | null; until: number } | null = null;
let enter: { id: string; until: number } | null = null;

export const grantManage = (actor: string | null, now = Date.now()) => void (manage = { actor, until: now + MANAGE_UNLOCK_MS });
export const manageGranted = (actor: string | null, now = Date.now()) => !!manage && manage.actor === actor && now < manage.until;
export const grantEnter = (id: string, now = Date.now()) => void (enter = { id, until: now + ENTER_UNLOCK_MS });
export function takeEnterGrant(id: string, now = Date.now()) {
  const ok = !!enter && enter.id === id && now < enter.until;
  enter = null;
  return ok;
}
export const endUnlocks = () => { manage = null; enter = null; };

export type PinCheck = { ok: true } | { ok: false; wait: number };
export async function checkPin(profile: Profile, pin: string, now = Date.now()): Promise<PinCheck> {
  const left = waitLeft(triesOf(profile.id), now);
  if (left > 0) return { ok: false, wait: left };
  if (profile.lock?.pin && (await verifyPin(pin, profile.lock.pin))) {
    clearTries(profile.id);
    return { ok: true };
  }
  return { ok: false, wait: waitLeft(recordFailure(profile.id, now), now) };
}

export interface Reauth { email: string; start(captchaToken?: string): Promise<void>; verify(code: string): Promise<void>; }
export type PinRequest =
  | { kind: "check"; title: string; text?: string; profiles: Profile[]; forgot?: Reauth }
  | { kind: "new"; title: string; text?: string }
  | { kind: "account"; title: string; text?: string; reauth: Reauth };
export type PinAnswer = { profile: string; pin: string } | "account" | { pin: string } | true | null;

type Asker = (request: PinRequest) => Promise<PinAnswer>;
let asker: Asker | null = null;
export function setPinAsker(fn: Asker) {
  asker = fn;
  return () => { if (asker === fn) asker = null; };
}
export const askPin = (request: PinRequest): Promise<PinAnswer> => (asker ? asker(request) : Promise.resolve(null));
