/** Pure authorization rules for entering/managing profiles and editing PINs/viewing limits. */
import type { Profile } from "./backend";

export type Unlock = { by: "none" } | { by: "pin"; profiles: Profile[] } | { by: "account" };
const NONE: Unlock = { by: "none" };

export const hasPin = (p: Profile | null | undefined) => !!p?.lock?.pin;
export const isRestricted = (p: Profile | null | undefined) => p?.lock?.viewingLimit != null;
export const guardiansOf = (profiles: Profile[]) => profiles.filter((p) => hasPin(p) && !isRestricted(p));
export const heldBack = (actor: Profile | null, profiles: Profile[]) => (actor ? isRestricted(actor) : profiles.some(isRestricted));

export function unlockToManage(actor: Profile | null, profiles: Profile[]): Unlock {
  if (!heldBack(actor, profiles)) return NONE;
  const guardians = guardiansOf(profiles);
  return guardians.length ? { by: "pin", profiles: guardians } : { by: "account" };
}

export const unlockToEnter = (target: Profile): Unlock => (hasPin(target) ? { by: "pin", profiles: [target] } : NONE);
export const unlockToChangeLock = unlockToEnter;
export const needsGuardianAdvice = (target: Profile, profiles: Profile[]) => !guardiansOf(profiles).some((p) => p.id !== target.id);
export const locksAvailable = (p: Profile | null | undefined) => p?.lock !== undefined;
