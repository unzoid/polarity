/** Profile PIN hash and viewing limit codec for cached profiles and database rows. */
import { count, isRecord, str } from "../parse";

export interface ProfileLock { pin: string | null; viewingLimit: number | null; hideUnrated: boolean; }
export interface LockRow { pin_hash?: string | null; viewing_limit?: number | null; viewing_hide_unrated?: boolean | null; }
export const NO_LOCK: ProfileLock = { pin: null, viewingLimit: null, hideUnrated: false };

const limitOf = (v: unknown): number | null => {
  const n = count(v);
  return n !== undefined && n >= 1 && n <= 21 ? n : null;
};

export function readLock(v: unknown): ProfileLock | undefined {
  if (!isRecord(v)) return;
  const viewingLimit = limitOf(v.viewingLimit);
  return { pin: str(v.pin) || null, viewingLimit, hideUnrated: viewingLimit !== null && v.hideUnrated === true };
}

export const lockFromRow = (r: LockRow): ProfileLock | undefined =>
  "pin_hash" in r && "viewing_limit" in r ? readLock({ pin: r.pin_hash, viewingLimit: r.viewing_limit, hideUnrated: r.viewing_hide_unrated }) : undefined;

export const lockToRow = (patch: Partial<ProfileLock>): LockRow => ({
  ...("pin" in patch && { pin_hash: patch.pin ?? null }),
  ...("viewingLimit" in patch && { viewing_limit: limitOf(patch.viewingLimit) }),
  ...("hideUnrated" in patch && { viewing_hide_unrated: patch.hideUnrated === true }),
});
