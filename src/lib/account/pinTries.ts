/** Per-profile wrong PIN exponential backoff persisted in localStorage. */
import { t } from "../i18n";
import { count, isRecord, num, storedJson } from "../parse";

export interface Tries { fails: number; until: number; }
export const FREE_TRIES = 3;
const [FIRST_WAIT_MS, MAX_WAIT_MS, KEY] = [30_000, 60 * 60_000, "polar.pinTries"];
const NONE: Tries = { fails: 0, until: 0 };

export const waitAfter = (fails: number): number =>
  fails < FREE_TRIES ? 0 : Math.min(FIRST_WAIT_MS * 2 ** (fails - FREE_TRIES), MAX_WAIT_MS);
export const afterFailure = (t: Tries, now: number): Tries => ({ fails: t.fails + 1, until: now + waitAfter(t.fails + 1) });
export const waitLeft = (t: Tries, now: number) => Math.max(0, Math.min(t.until - now, waitAfter(t.fails)));

function readAll(): Record<string, Tries> {
  const v = storedJson(globalThis.localStorage, KEY);
  if (!isRecord(v)) return {};
  return Object.fromEntries(
    Object.entries(v).flatMap(([id, t]) => {
      const [fails, until] = isRecord(t) ? [count(t.fails), num(t.until)] : [undefined, undefined];
      return fails !== undefined && until !== undefined ? [[id, { fails, until }]] : [];
    }),
  );
}

function writeAll(all: Record<string, Tries>) {
  try {
    if (Object.keys(all).length) localStorage.setItem(KEY, JSON.stringify(all));
    else localStorage.removeItem(KEY);
  } catch {}
}

export const triesOf = (profileId: string): Tries => readAll()[profileId] ?? NONE;
export function recordFailure(profileId: string, now = Date.now()): Tries {
  const all = readAll();
  const next = afterFailure(all[profileId] ?? NONE, now);
  writeAll({ ...all, [profileId]: next });
  return next;
}
export function clearTries(profileId: string) {
  const all = readAll();
  if (!(profileId in all)) return;
  delete all[profileId];
  writeAll(all);
}
export function waitText(ms: number): string {
  const s = Math.ceil(ms / 1000);
  return s < 60
    ? t("profile.pin.tryAgainSeconds", { count: s })
    : t("profile.pin.tryAgainMinutes", { count: Math.ceil(s / 60) });
}
