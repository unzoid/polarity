/** Notices for unsealed synced API keys and keyed add-on links (names only, never values). */
import { storeLocal } from "../errors";
import { storedJson } from "../parse";
import { createListeners } from "../store";
import { linkHasKey } from "./keyedLink";
import type { Secrets } from "./secrets";

export const exposedNames = (keys: Record<string, unknown>, addons: { id: string; url: string }[]): string[] =>
  [
    ...Object.entries(keys).flatMap(([k, v]) => (typeof v === "string" && v ? [`key:${k}`] : [])),
    ...addons.flatMap((a) => (linkHasKey(a.url) ? [`addon:${a.id}`] : [])),
  ].sort();

export const secretsExposed = (secrets: Secrets | undefined): boolean =>
  !!secrets && (Object.values(secrets.keys).some(Boolean) || secrets.addons.some(linkHasKey));

const seenKey = (space: string) => `polar.secretsNoticeSeen.${space}`;
const toldKey = (space: string) => `polar.secretsSyncTold.${space}`;

export function noticeDue(space: string, exposed: string[]): boolean {
  const seen = storedJson(localStorage, seenKey(space));
  const known = new Set(Array.isArray(seen) ? seen : []);
  return exposed.some((name) => !known.has(name));
}

export const dismissNotice = (space: string, exposed: string[]) => storeLocal(seenKey(space), JSON.stringify(exposed));

const listeners = createListeners<[string]>();
export const onFirstPlainSync = listeners.subscribe;
export function noteFirstPlainSync(space: string) {
  if (localStorage.getItem(toldKey(space))) return;
  storeLocal(toldKey(space), "1");
  listeners.emit(space);
}
export const forgetNotices = (space: string) => { localStorage.removeItem(seenKey(space)); localStorage.removeItem(toldKey(space)); };
