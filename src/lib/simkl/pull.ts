import { storeLocal } from "../errors";
import { isRecord, num, str, storedJson } from "../parse";
import { collectSeasonEpisodes, createLocalStore, createRatingsStore, latestIso, mergeLibraryItem, readTs, selectImportPlan, spaceKey, timeMoved, validRating10, watchedProgress, type ImportChoice, type PullResult, type ServiceRatings, type StorageSlice } from "../syncCore/sync";
import type { ContentType, LibraryItem, Progress } from "../types";
import { simkl, simklQuotaLow, type SimklCaller } from "./api";
import { polarityIdOf, polarityIdsOf, positiveId as positive, SIMKL_KINDS, simklKindOf, SIMKL_STATUSES as STATUSES, simklTitleOf, type SimklKind, type SimklStatus } from "./items";
import type { SimklLink } from "./linking";
import { pendingSimklOps } from "./queue";

export interface SimklSeen { all: string; kinds: Partial<Record<SimklKind, { lists: string; removed: string; rated: string }>> }
export interface SimklItem { kind: SimklKind; status: SimklStatus; simkl?: number }
export type SimklItems = Record<string, SimklItem>;
export interface SimklEntry { id: string; type: ContentType; name: string; item: SimklItem; raw: Record<string, unknown> }
export interface SimklPullDeps { storage: StorageSlice; get: (path: string, query: Record<string, string>, caller: SimklCaller) => Promise<unknown>; importLibrary: (library: LibraryItem[], progress: Progress[], space?: string | null) => Promise<unknown>; quotaLow: () => boolean; isActive?: () => boolean }
export type SimklPullResult = PullResult;
export type SimklRatings = ServiceRatings;
export const validSimklRating = validRating10;
export interface SimklImportPreview { library: LibraryItem[]; progress: Progress[]; listed: number; watchedFilms: number; watchedEpisodes: number; unlinked: number }
export type SimklImportChoice = ImportChoice;
export interface SimklImportDeps { get: (path: string, query: Record<string, string>, caller: SimklCaller) => Promise<unknown> }

export const simklSeenKey = spaceKey("polar.simkl.seen");
const ACTIVITY: Record<SimklKind, string> = { shows: "tv_shows", movies: "movies", anime: "anime" };
const listOfKind = (kind: SimklKind, answer: unknown) => (isRecord(answer) && Array.isArray(answer[kind]) ? (answer[kind] as unknown[]) : []);
const ratingStore = createRatingsStore("simkl", /^(tt\d{1,10}|kitsu:\d{1,10})$/);
export const { key: simklRatingsKey, read: readSimklRatings, get: simklRatings, onChange: onSimklRatings, keep: keepSimklRating, forget: forgetSimklRatings } = ratingStore;

export function simklRatingRows(answer: unknown): [string, number | null][] {
  const out: [string, number | null][] = [];
  if (!isRecord(answer)) return out;
  for (const kind of ["movies", "shows", "anime"] as const) {
    for (const v of listOfKind(kind, answer)) {
      const title = simklTitleOf(v), rating = isRecord(v) ? (v.user_rating === null ? null : num(v.user_rating)) : undefined;
      if (title && (rating === null || validSimklRating(rating))) for (const id of polarityIdsOf(kind, title.ids)) out.push([id, rating]);
    }
  }
  return out;
}

export async function pullSimklRatings(
  space: string | null, caller: SimklCaller, get: (path: string, query: Record<string, string>, caller: SimklCaller) => Promise<unknown>,
  storage: StorageSlice, since?: { all: string; kinds: readonly SimklKind[] },
) {
  const delta: [string, number | null][] = [];
  for (const kind of since ? since.kinds : SIMKL_KINDS) {
    const answer = since ? await get(`/sync/ratings/${kind}`, { date_from: since.all }, caller) : await get(`/sync/ratings/${kind}/1,2,3,4,5,6,7,8,9,10`, {}, caller);
    delta.push(...simklRatingRows(answer));
  }
  const ratings: SimklRatings = since ? { ...simklRatings(space, storage) } : {};
  for (const [id, rating] of delta) if (rating === null) delete ratings[id]; else ratings[id] = rating;
  return ratingStore.commit(space, storage, ratings, pendingSimklOps(space, storage), (op) =>
    op.ref.kind === "episode" ? undefined : "imdb" in op.ref.ids ? op.ref.ids.imdb : `kitsu:${op.ref.ids.kitsu}`,
  );
}

function readSeenKinds(v: unknown, fromApi: boolean): SimklSeen | undefined {
  const all = isRecord(v) ? str(v.all) : undefined;
  if (!all) return undefined;
  const rec = v as Record<string, unknown>, src = fromApi ? rec : isRecord(rec.kinds) ? rec.kinds : {}, kinds: SimklSeen["kinds"] = {};
  for (const kind of SIMKL_KINDS) {
    const k = src[fromApi ? ACTIVITY[kind] : kind];
    if (isRecord(k)) kinds[kind] = fromApi
      ? { lists: latestIso(STATUSES.map((s) => str(k[s]))), removed: str(k.removed_from_list) ?? "", rated: str(k.rated_at) ?? "" }
      : { lists: str(k.lists) ?? "", removed: str(k.removed) ?? "", rated: str(k.rated) ?? "" };
  }
  return { all, kinds };
}
export const readActivities = (v: unknown) => readSeenKinds(v, true);
export const readSeen = (v: unknown) => readSeenKinds(v, false);

export function readItems(v: unknown): SimklItems {
  const items: SimklItems = {};
  if (isRecord(v)) for (const [id, item] of Object.entries(v)) {
    if (!isRecord(item) || !SIMKL_KINDS.includes(item.kind as SimklKind) || !STATUSES.includes(item.status as SimklStatus)) continue;
    const n = num(item.simkl);
    items[id] = { kind: item.kind as SimklKind, status: item.status as SimklStatus, ...(n !== undefined ? { simkl: n } : {}) };
  }
  return items;
}

const itemStore = createLocalStore(spaceKey("polar.simkl.items"), readItems);
export const { key: simklItemsKey, onChange: onSimklItems } = itemStore;
export const simklItems = (space: string | null, storage: Pick<Storage, "getItem"> = localStorage): SimklItems => itemStore.get(storage, space);
export function noteSimklItem(space: string | null, id: string, item: SimklItem | null, storage: Pick<Storage, "getItem" | "setItem"> = localStorage) {
  const items = { ...simklItems(space, storage) };
  if (item) items[id] = { ...items[id], ...item }; else delete items[id];
  itemStore.write(storage, items, space);
}

function readEntry(kind: SimklKind, v: unknown): SimklEntry | undefined {
  const title = simklTitleOf(v), rawStatus = isRecord(v) ? str(v.status) : undefined, status = rawStatus === "notinteresting" ? "dropped" : rawStatus;
  if (!isRecord(v) || !title || !STATUSES.includes(status as SimklStatus)) return undefined;
  const id = polarityIdOf(kind, title.ids);
  if (!id) return undefined;
  const n = isRecord(title.ids) ? positive(title.ids.simkl) : undefined, film = kind === "movies" || (kind === "anime" && str(v.anime_type) === "movie");
  return { id, type: film ? "movie" : "series", name: str(title.title) ?? id, item: { kind, status: status as SimklStatus, ...(n ? { simkl: n } : {}) }, raw: v };
}

export function watchedSince(entry: SimklEntry, since: number): Progress[] {
  const { id, type, name, raw } = entry;
  if (type === "movie") {
    const at = readTs(raw.last_watched_at);
    return entry.item.status === "completed" && at > since ? [watchedProgress(id, id, type, name, at)] : [];
  }
  const seasons = Array.isArray(raw.seasons) ? raw.seasons.filter(isRecord) : [], kitsu = id.startsWith("kitsu:");
  return (kitsu ? seasons.length !== 1 : entry.item.kind === "anime") ? [] : collectSeasonEpisodes(seasons, { id, name, tsKey: "watched_at", since, kitsu });
}

export const entriesOf = (kind: SimklKind, answer: unknown): SimklEntry[] => listOfKind(kind, answer).map((v) => readEntry(kind, v)).filter((e): e is SimklEntry => !!e);
const watchlistRow = (e: SimklEntry): LibraryItem => { const added = readTs(e.raw.added_to_watchlist_at); return { id: e.id, type: e.type, name: e.name, addedAt: Number.isFinite(added) ? added : 0 }; };
const simklGet = (path: string, query: Record<string, string>, caller: SimklCaller) => simkl("GET", path, undefined, caller, query);
export const realSimklPullDeps = (importLibrary: SimklPullDeps["importLibrary"], isActive?: () => boolean): SimklPullDeps => ({ storage: localStorage, get: simklGet, importLibrary, quotaLow: () => simklQuotaLow(), isActive });
export const realSimklImportDeps = (): SimklImportDeps => ({ get: simklGet });

function overlayPendingSimklItems(items: SimklItems, ops: ReturnType<typeof pendingSimklOps>) {
  for (const op of ops) {
    if (op.list !== "watchlist" || op.ref.kind === "episode") continue;
    const id = "imdb" in op.ref.ids ? op.ref.ids.imdb : `kitsu:${op.ref.ids.kitsu}`;
    if (op.remove) delete items[id];
    else if (typeof op.extra?.to === "string" && STATUSES.includes(op.extra.to as SimklStatus)) {
      items[id] = { ...items[id], kind: items[id]?.kind ?? simklKindOf(op.ref), status: op.extra.to as SimklStatus };
    }
  }
}

export async function pullSimkl(space: string | null, link: SimklLink, deps: SimklPullDeps): Promise<SimklPullResult | null> {
  const LOW = Symbol(), caller = { token: link.token };
  const active = () => !deps.isActive || deps.isActive();
  const check = () => { if (deps.quotaLow()) throw LOW; };
  const getItems = (kind: SimklKind, query: Record<string, string>) => (check(), deps.get(`/sync/all-items/${kind}`, query, caller));
  try {
    check();
    const now = readActivities(await deps.get("/sync/activities", {}, caller));
    if (!active()) return null;
    if (!now) return { watched: 0, listed: 0 };
    const seen = readSeen(storedJson(deps.storage, simklSeenKey(space)));
    const keep = () => storeLocal(simklSeenKey(space), JSON.stringify(now), deps.storage);
    if (!seen) {
      const items: SimklItems = {};
      for (const kind of SIMKL_KINDS) for (const e of entriesOf(kind, await getItems(kind, { extended: "ids_only" }))) items[e.id] = e.item;
      if (!active()) return null;
      overlayPendingSimklItems(items, pendingSimklOps(space, deps.storage));
      itemStore.write(deps.storage, items, space);
      check();
      await pullSimklRatings(space, caller, deps.get, deps.storage);
      if (!active()) return null;
      return (keep(), null);
    }
    const ratingsRead = simklRatings(space, deps.storage) !== undefined;
    if (now.all === seen.all && ratingsRead) return { watched: 0, listed: 0 };
    const snapshot = simklItems(space, deps.storage), since = Date.parse(seen.all) || 0, progress: Progress[] = [], library: LibraryItem[] = [];
    const removedKinds = new Map<SimklKind, Set<number>>();
    const updatedItems: [string, SimklItem][] = [];
    for (const kind of SIMKL_KINDS) {
      const [was, is] = [seen.kinds[kind], now.kinds[kind]];
      if (timeMoved(is?.removed, was?.removed)) {
        const still = new Set(listOfKind(kind, await getItems(kind, { extended: "simkl_ids_only" })).map((v) => { const t = simklTitleOf(v); return t && isRecord(t.ids) ? positive(t.ids.simkl) : undefined; }).filter((n): n is number => !!n));
        removedKinds.set(kind, still);
      }
      if (!timeMoved(is?.lists, was?.lists)) continue;
      for (const e of entriesOf(kind, await getItems(kind, { date_from: seen.all, extended: "full", episode_watched_at: "yes" }))) {
        const before = snapshot[e.id];
        updatedItems.push([e.id, e.item]);
        progress.push(...watchedSince(e, since));
        if (link.watchlist && e.item.status === "plantowatch" && before?.status !== "plantowatch" && !library.some((l) => l.id === e.id)) library.push(watchlistRow(e));
      }
    }
    const rated = SIMKL_KINDS.filter((kind) => timeMoved(now.kinds[kind]?.rated, seen.kinds[kind]?.rated));
    if (!ratingsRead || rated.length) { check(); await pullSimklRatings(space, caller, deps.get, deps.storage, ratingsRead ? { all: seen.all, kinds: rated } : undefined); }
    if (!active()) return null;
    if (progress.length || library.length) await deps.importLibrary(library, progress, space);
    if (!active()) return null;
    const merged: SimklItems = { ...simklItems(space, deps.storage) };
    for (const [kind, still] of removedKinds) {
      for (const [id, item] of Object.entries(merged)) if (item.kind === kind && item.simkl && !still.has(item.simkl)) delete merged[id];
    }
    for (const [id, item] of updatedItems) merged[id] = item;
    overlayPendingSimklItems(merged, pendingSimklOps(space, deps.storage));
    itemStore.write(deps.storage, merged, space);
    keep();
    return { watched: progress.length, listed: library.length };
  } catch (e) { if (e === LOW) return null; throw e; }
}

export const forgetSimklSeen = (space: string | null, storage: Pick<Storage, "removeItem"> = localStorage) =>
  (storage.removeItem(simklSeenKey(space)), itemStore.forget(storage, space), forgetSimklRatings(space, storage));

export async function readSimklImport(token: string, deps: SimklImportDeps = realSimklImportDeps()): Promise<SimklImportPreview> {
  const library = new Map<string, LibraryItem>(), progress: Progress[] = [];
  let unlinked = 0;
  for (const kind of SIMKL_KINDS) {
    const answer = await deps.get(`/sync/all-items/${kind}`, { extended: "full", episode_watched_at: "yes" }, { token });
    const entries = entriesOf(kind, answer);
    unlinked += listOfKind(kind, answer).length - entries.length;
    for (const e of entries) {
      progress.push(...watchedSince(e, 0));
      if (e.item.status === "plantowatch") mergeLibraryItem(library, watchlistRow(e));
    }
  }
  const watchedFilms = progress.filter((p) => p.type === "movie").length;
  return { library: [...library.values()], progress, listed: library.size, watchedFilms, watchedEpisodes: progress.length - watchedFilms, unlinked };
}
export const planSimklImport = selectImportPlan;
