import { useSyncExternalStore } from "react";
import { isRecord, num } from "../parse";
import type { StorageSlice } from "../syncCore/http";
import { useServiceLink } from "../syncCore/link";
import type { Caller, EntryChange, ListEntry, Viewer } from "./entry";
import { flushListForSpace, forgetListEntries, isListPaused, keepEntry, listSpace, onListEntries, seenEntry, syncList } from "./listSync";
import { finishMalSignIn, type TokenRelay } from "./malSignIn";
import { clearQueue, enqueue, type ListOp } from "./queue";
import { getLink, listClient, listLinkChanged, onLinkChange, removeLink, renewable, saveLink, type Link, type ListService } from "./services";

export const ANILIST_CLIENT_ID = "";
export const ANILIST_TOKEN_LIFE = 365 * 24 * 60 * 60_000;
export const anilistAuthorizeUrl = (clientId: string = ANILIST_CLIENT_ID): string | null =>
  /^\d+$/.test(clientId) ? `https://anilist.co/api/v2/oauth/authorize?client_id=${clientId}&response_type=token` : null;
export interface SignIn { token: string; expiresAt: number }

const JWT = /^[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}$/, MAX_TOKEN = 4096;

export function readSignIn(text: string, now: number): SignIn | null {
  const s = text.trim();
  if (!s || s.length > MAX_TOKEN * 2) return null;
  let token = s, expiresIn: number | undefined;
  const hash = s.indexOf("#");
  if (hash >= 0 || s.includes("access_token=")) {
    const params = new URLSearchParams(hash >= 0 ? s.slice(hash + 1) : s.slice(s.indexOf("?") + 1)), found = params.get("access_token");
    if (!found) return null;
    token = found;
    const seconds = Number(params.get("expires_in"));
    if (Number.isFinite(seconds) && seconds > 0) expiresIn = seconds * 1000;
  }
  if (token.length > MAX_TOKEN || !JWT.test(token)) return null;
  let exp: number | undefined;
  try {
    const part = token.split(".")[1].replace(/-/g, "+").replace(/_/g, "/");
    const claims: unknown = JSON.parse(atob(part.padEnd(Math.ceil(part.length / 4) * 4, "=")));
    const raw = isRecord(claims) ? num(claims.exp) : undefined;
    if (raw !== undefined) exp = raw * 1000;
  } catch { /* ignore */ }
  const expiresAt = expiresIn !== undefined ? now + expiresIn : (exp ?? now + ANILIST_TOKEN_LIFE);
  return expiresAt > now ? { token, expiresAt } : null;
}

export class NotASignIn extends Error { constructor(service = "AniList") { super(`That isn't a ${service} sign-in code`); this.name = "NotASignIn"; } }
export interface LinkingDeps {
  now: () => number; viewer: (caller: Caller) => Promise<Viewer>; saveLink: (space: string | null, link: Link) => Promise<void>;
  removeLink: (space: string | null) => Promise<void>; storage: StorageSlice; changed: (space: string | null) => void; tokenRelay?: TokenRelay;
}

export { onLinkChange };
const realDeps = (service: ListService): LinkingDeps => ({
  now: Date.now, viewer: listClient(service).viewer, saveLink: (space, link) => saveLink(service, space, link),
  removeLink: (space) => removeLink(service, space), storage: localStorage, changed: () => (listLinkChanged(), void syncList(true)),
});

async function saveViewerLink<T extends { token: string; expiresAt: number }>(space: string | null, auth: T | null, service: string, deps: LinkingDeps): Promise<Link> {
  if (!auth) throw new NotASignIn(service);
  const who = await deps.viewer({ token: auth.token });
  const link: Link = { ...auth, userId: who.id, userName: who.name, scoreFormat: who.scoreFormat, adult: who.adult };
  await deps.saveLink(space, link);
  deps.changed(space);
  return link;
}

export const linkAniList = (space: string | null, pasted: string, deps: LinkingDeps = realDeps("anilist")) => saveViewerLink(space, readSignIn(pasted, deps.now()), "AniList", deps);
export const linkMal = async (space: string | null, pasted: string, deps: LinkingDeps = realDeps("mal")) =>
  saveViewerLink(space, await finishMalSignIn(space, pasted, { storage: deps.storage, now: deps.now(), relay: deps.tokenRelay }), "MyAnimeList", deps);

export async function unlinkList(service: ListService, space: string | null, deps: LinkingDeps = realDeps(service)): Promise<void> {
  await deps.removeLink(space);
  clearQueue(service, space, deps.storage);
  forgetListEntries(service, space);
  deps.changed(space);
}

const commit = (service: ListService, space: string | null, op: ListOp, entry: ListEntry | null, mediaId: number) => (
  enqueue(service, space, op),
  keepEntry(service, space, entry, mediaId),
  void (isListPaused() && space === null && listSpace() === null ? flushListForSpace(service, space) : syncList())
);
export function changeEntry(service: ListService, space: string | null, mediaId: number, before: ListEntry | null, change: EntryChange, now = Date.now()): ListEntry {
  const after: ListEntry = {
    id: before?.id ?? (service === "mal" ? mediaId : 0), mediaId,
    status: change.status ?? before?.status ?? "PLANNING", progress: change.progress ?? before?.progress ?? 0,
    score: change.score ?? before?.score ?? 0, repeat: change.repeat ?? before?.repeat ?? 0, updatedAt: Math.floor(now / 1000),
  };
  commit(service, space, { kind: "set", mediaId, change: before ? change : { status: after.status, ...change } }, after, mediaId);
  return after;
}
export const removeEntry = (service: ListService, space: string | null, mediaId: number) => commit(service, space, { kind: "remove", mediaId }, null, mediaId);

export type LinkState = "none" | "linked" | "expired" | "refused";
export const linkState = (link: Link | undefined, now: number): LinkState => !link ? "none" : link.refused ? "refused" : renewable(link, now) ? "linked" : "expired";
export const listLink = (service: ListService, space: string | null) => getLink(service, space);

export interface ScoreScale { max: number; step: number; labels?: string[] }
const SCALES: Record<string, ScoreScale> = {
  POINT_100: { max: 100, step: 1 }, POINT_10_DECIMAL: { max: 10, step: 0.1 },
  POINT_5: { max: 5, step: 1, labels: ["★", "★★", "★★★", "★★★★", "★★★★★"] }, POINT_3: { max: 3, step: 1, labels: ["Disliked", "Neutral", "Liked"] },
};
export const scoreScale = (format: string): ScoreScale => SCALES[format] ?? { max: 10, step: 1 };
export const fitScore = (value: number, scale: ScoreScale): number | null =>
  Number.isFinite(value) ? Math.round(Math.round(Math.min(Math.max(value, 0), scale.max) / scale.step) * scale.step * 10) / 10 : null;

export const useListSpace = (): string | null => useSyncExternalStore(onListEntries, listSpace);
export function useListLink(service: ListService) {
  const space = useListSpace();
  return useServiceLink(space, () => listLink(service, space), onLinkChange, (link) => linkState(link, Date.now()), [service]);
}
export const useSeenEntry = (service: ListService, mediaId: number): ListEntry | undefined =>
  useSyncExternalStore(onListEntries, () => seenEntry(service, mediaId, listSpace()));
