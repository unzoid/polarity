import { num, str } from "../parse";
import { createListeners } from "../store";
import { createKeychainLinkStore, createRefreshLock, resolveRefreshableLink } from "../syncCore/link";
import { changedSince, deleteEntry, entryFor, saveEntry, viewer, wholeList } from "./anilistList";
import { SignedOut, type Caller, type EntryChange, type ListEntry, type ListStatus, type Viewer } from "./entry";
import { malChangedSince, malDeleteEntry, malEntryFor, malSaveEntry, malViewer, malWholeList } from "./malList";
import { refreshMal } from "./malSignIn";

export type ListService = "anilist" | "mal";
export const LIST_SERVICES: readonly ListService[] = ["anilist", "mal"];
export interface Link { token: string; expiresAt: number; refreshToken?: string; refreshBy?: number; userId: number; userName: string; scoreFormat: string; adult: boolean; refused?: boolean }
export const linkName = (service: ListService, space: string | null) => `polar.link.${service}.${space ?? "local"}`;

export const { setStorage: setLinkStorage, read: readLink, get: getLink, save: saveLink, remove: removeLink } =
  createKeychainLinkStore<Link, [ListService, string | null]>(linkName, (v) => {
    const [token, expiresAt, userId, refreshToken, refreshBy] = [str(v.token), num(v.expiresAt), num(v.userId), str(v.refreshToken), num(v.refreshBy)];
    if (!token || expiresAt === undefined || userId === undefined) return undefined;
    return {
      token, expiresAt, userId, userName: str(v.userName) ?? "", scoreFormat: str(v.scoreFormat) ?? "POINT_10", adult: v.adult === true,
      ...(refreshToken && refreshBy !== undefined ? { refreshToken, refreshBy } : {}), ...(v.refused === true ? { refused: true } : {}),
    };
  });

export const usable = (link: Link | undefined, now: number): link is Link => !!link && !link.refused && link.expiresAt > now;
export const renewable = (link: Link | undefined, now: number): link is Link =>
  !!link && !link.refused && (link.expiresAt > now || (!!link.refreshToken && (link.refreshBy ?? 0) > now));

export interface ListClient {
  service: ListService; name: string; statusNames: Record<ListStatus, string>; idKey: "anilist" | "mal";
  viewer: (caller: Caller) => Promise<Viewer>; entryFor: (userId: number, mediaId: number, caller: Caller) => Promise<ListEntry | null>;
  saveEntry: (mediaId: number, change: EntryChange, caller: Caller) => Promise<ListEntry>; deleteEntry: (entryId: number, caller: Caller) => Promise<void>;
  wholeList: (userId: number, caller: Caller) => Promise<ListEntry[]>; changedSince: (userId: number, since: number, caller: Caller) => Promise<ListEntry[]>;
  refresh?: (link: Link, now: number) => Promise<Link>;
}

const CLIENTS: Record<ListService, ListClient> = {
  anilist: {
    service: "anilist", name: "AniList", idKey: "anilist",
    statusNames: { CURRENT: "Watching", PLANNING: "Plan to watch", COMPLETED: "Completed", PAUSED: "Paused", DROPPED: "Dropped", REPEATING: "Rewatching" },
    viewer, entryFor, saveEntry, deleteEntry, wholeList, changedSince,
  },
  mal: {
    service: "mal", name: "MyAnimeList", idKey: "mal",
    statusNames: { CURRENT: "Watching", PLANNING: "Plan to Watch", COMPLETED: "Completed", PAUSED: "On-Hold", DROPPED: "Dropped", REPEATING: "Re-watching" },
    viewer: malViewer, entryFor: malEntryFor, saveEntry: malSaveEntry, deleteEntry: malDeleteEntry, wholeList: malWholeList, changedSince: malChangedSince,
    refresh: async (link, now) => { if (!link.refreshToken) throw new SignedOut("MyAnimeList"); return { ...link, ...(await refreshMal(link.refreshToken, now)) }; },
  },
};

export const listClient = (service: ListService): ListClient => CLIENTS[service];

const linkListeners = createListeners();
export const onLinkChange = linkListeners.subscribe;
export const listLinkChanged = linkListeners.emit;

export interface LiveLinkDeps {
  now: () => number; getLink: (service: ListService, space: string | null) => Promise<Link | undefined>;
  saveLink: (service: ListService, space: string | null, link: Link) => Promise<void>; client: (service: ListService) => ListClient;
  onRefused?: () => void;
}

const lock = createRefreshLock<Link | undefined>();
export const liveLink = (service: ListService, space: string | null, renew = false, deps: LiveLinkDeps = { now: Date.now, getLink, saveLink, client: listClient, onRefused: listLinkChanged }): Promise<Link | undefined> =>
  lock(`${service}.${space ?? "local"}`, () => {
    const { refresh } = deps.client(service);
    return resolveRefreshableLink({
      now: deps.now(), renew, refreshAhead: 2 * 24 * 60 * 60_000,
      getLink: () => deps.getLink(service, space), saveLink: (next) => deps.saveLink(service, space, next),
      refresh: (link, now) => refresh!(link, now), isSignedOut: (e) => e instanceof SignedOut,
      onRefused: deps.onRefused ?? listLinkChanged,
      canUse: renewable, canRefresh: (link) => !!refresh && !!link.refreshToken,
    });
  });
