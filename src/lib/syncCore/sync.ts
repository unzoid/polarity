import { api } from "../api";
import { storeLocal } from "../errors";
import { onLibraryToggle } from "../library/libraryEvents";
import { queryClient } from "../net/queryClient";
import { keys } from "../net/queryKeys";
import { isRecord, num, storedJson } from "../parse";
import { createListeners } from "../store";
import type { ContentType, LibraryItem, Progress } from "../types";
import { positiveInt, readTs, spaceKey, type MediaList, type Space, type StorageSlice, type TokenCaller } from "./http";

export * from "./http";
export type ScrobbleAction = "start" | "pause" | "stop";
export type ScrobbleOutcome = "watched" | "sent" | "none";
export type ServiceRatings = Record<string, number>;
export const WATCHED_THRESHOLD = 80;
export interface PullResult { watched: number; listed: number }
export interface ImportChoice { library: boolean; watched: boolean }
export interface ScrobbleDeps<L, C = TokenCaller> { liveLink: (renew: boolean) => Promise<L | undefined>; send: (path: string, body: unknown, caller: C) => Promise<unknown> }

export async function runScrobble<L extends { token: string }>(opts: ScrobbleDeps<L> & {
  action: ScrobbleAction; body: Record<string, unknown>; progress: number;
  isSignedOut: (e: unknown) => boolean; onAnswer: (answer: unknown, progress: number) => ScrobbleOutcome; onError: (e: unknown, progress: number) => ScrobbleOutcome;
}): Promise<ScrobbleOutcome> {
  const p = Math.round(Math.min(Math.max(opts.progress, 0), 100) * 100) / 100, body = { ...opts.body, progress: p };
  for (const renew of [false, true]) {
    const link = await opts.liveLink(renew).catch(() => undefined);
    if (!link) return "none";
    try { return opts.onAnswer(await opts.send(`/scrobble/${opts.action}`, body, { token: link.token }), p); } catch (e) {
      if (opts.isSignedOut(e) && !renew) continue;
      return opts.onError(e, p);
    }
  }
  return "none";
}

export function createLocalStore<T, K extends unknown[]>(keyOf: (...args: K) => string, parse: (v: unknown) => T) {
  const listeners = createListeners();
  const cache = new WeakMap<Pick<Storage, "getItem">, Map<string, { raw: string | null; parsed: T }>>();
  const get = (storage: Pick<Storage, "getItem">, ...args: K): T => {
    const key = keyOf(...args);
    const raw = storage.getItem(key);
    let byKey = cache.get(storage);
    const hit = byKey?.get(key);
    if (hit && hit.raw === raw) return hit.parsed;
    let parsed: T;
    if (raw == null) {
      parsed = parse(undefined);
    } else {
      try { parsed = parse(JSON.parse(raw)); } catch { parsed = parse(undefined); }
    }
    if (!byKey) cache.set(storage, (byKey = new Map()));
    byKey.set(key, { raw, parsed });
    return parsed;
  };
  return {
    key: keyOf, onChange: listeners.subscribe, emit: listeners.emit, read: parse,
    getRaw: (storage: Pick<Storage, "getItem">, ...args: K) => storedJson(storage, keyOf(...args)),
    get,
    write: (storage: Pick<Storage, "setItem">, value: T, ...args: K) => (storeLocal(keyOf(...args), JSON.stringify(value), storage), listeners.emit()),
    forget: (storage: Pick<Storage, "removeItem">, ...args: K) => (storage.removeItem(keyOf(...args)), listeners.emit()),
  };
}

export const validRating10 = (n: unknown): n is number => typeof n === "number" && Number.isInteger(n) && n >= 1 && n <= 10;

export function createRatingsStore(service: string, idRe: RegExp) {
  const ls = createLocalStore(spaceKey(`polar.${service}.ratings`), (v: unknown): ServiceRatings => {
    const out: ServiceRatings = {};
    if (isRecord(v)) for (const [id, n] of Object.entries(v)) if (idRe.test(id) && validRating10(n)) out[id] = n;
    return out;
  });
  const get = (space: Space, storage: Pick<Storage, "getItem"> = localStorage) => {
    const raw = storage.getItem(ls.key(space));
    return raw == null ? undefined : ls.get(storage, space);
  };
  const write = (space: Space, ratings: ServiceRatings, storage: StorageSlice) => ls.write(storage, ratings, space);
  const overlayPending = <Op extends { list: string; remove?: true; extra?: Record<string, string | number> }>(ratings: ServiceRatings, ops: Op[], idOf: (op: Op) => string | undefined) => {
    for (const op of ops) { const id = op.list === "ratings" ? idOf(op) : undefined; if (id) if (op.remove) delete ratings[id]; else if (validRating10(op.extra?.rating)) ratings[id] = op.extra.rating; }
  };
  return {
    key: ls.key, read: ls.read, get, onChange: ls.onChange, write, overlayPending,
    keep: (space: Space, id: string, rating: number | null, storage: StorageSlice = localStorage) => {
      const ratings = { ...get(space, storage) };
      if (rating === null) delete ratings[id]; else ratings[id] = rating;
      write(space, ratings, storage);
    },
    forget: (space: Space, storage: Pick<Storage, "removeItem"> = localStorage) => ls.forget(storage, space),
    commit: <Op extends { list: string; remove?: true; extra?: Record<string, string | number> }>(
      space: Space, storage: StorageSlice, ratings: ServiceRatings, ops: Op[], idOf: (op: Op) => string | undefined,
    ) => (overlayPending(ratings, ops, idOf), write(space, ratings, storage), Object.keys(ratings).length),
  };
}

export async function importLibraryChanges(library: LibraryItem[], progress: Progress[], space?: Space) {
  await api.importLibrary(library, progress, space === undefined ? undefined : (space ?? "local"));
  for (const key of [keys.history, keys.continue, keys.progressAll, keys.library]) queryClient.invalidateQueries({ queryKey: key });
}

export function createSyncRunner(
  run: (space: Space, looking: boolean, isActive: () => boolean) => Promise<void>,
  opts: { onSpaceChange?: (next: Space) => void; onFocusLook?: (lookedAt: number) => boolean; initialDelayMs?: number } = {},
) {
  let space: Space = null, sending: Promise<void> | null = null, again: false | true | "look" = false, lookedAt = -Infinity;
  let paused = false, gen = 0;
  const sync = (look = false): Promise<void> => {
    if (paused) return Promise.resolve();
    if (sending) return (again = look || again === "look" ? "look" : true, sending);
    again = look ? "look" : true;
    sending = (async () => {
      while (again && !paused) {
        const looking = again === "look";
        again = false;
        const runSpace = space, runGen = gen;
        await run(runSpace, looking, () => !paused && gen === runGen && space === runSpace);
      }
    })().finally(() => { sending = null; });
    return sending;
  };
  if (typeof window !== "undefined") {
    window.addEventListener("focus", () => void sync(opts.onFocusLook ? opts.onFocusLook(lookedAt) : false));
    window.addEventListener("online", () => void sync());
    if (opts.initialDelayMs !== undefined) window.setTimeout(() => void sync(true), opts.initialDelayMs);
  }
  return {
    space: () => space,
    paused: () => paused,
    setSpace: (next: Space) => { if (next !== space || paused) gen++; paused = false; space = next; opts.onSpaceChange?.(next); void sync(true); },
    pause: (resetSpace = false) => {
      gen++;
      paused = true;
      again = false;
      if (resetSpace) {
        space = null;
        opts.onSpaceChange?.(null);
      }
    },
    sync,
    reset: () => { gen++; paused = false; space = null; sending = null; again = false; lookedAt = -Infinity; },
    markLooked: (at: number) => { lookedAt = at; },
  };
}

export interface MediaSyncDeps<L, R, F = unknown> {
  storage: StorageSlice; getLink: (space: Space) => Promise<L | undefined>; liveLink: (space: Space) => Promise<L | undefined>;
  flush: (space: Space) => Promise<F>; pull: (space: Space, link: L, isActive?: () => boolean) => Promise<R | null>; now: () => number;
}

export function createMediaSyncCoordinator<
  L extends { refused?: boolean; watchlist?: boolean }, Ref extends { kind: string },
  Op extends { list: MediaList; remove?: true; ref: Ref; extra?: Record<string, string | number> }, R, F = unknown,
>(cfg: Pick<MediaSyncDeps<L, R, F>, "getLink" | "liveLink" | "flush" | "pull"> & {
  name: string; lookEvery: number; refOf: (videoId: string, type: ContentType) => Ref | undefined;
  ratingId: (item: { id: string }, ref: Ref) => string; keepRating: (space: Space, id: string, rating: number | null, storage: StorageSlice) => void;
  pendingCount: (space: Space, storage: StorageSlice) => number; enqueue: (space: Space, ops: Op[], storage: StorageSlice) => void;
  saveLink: (space: Space, link: L) => Promise<void>; notifyLinkChanged: () => void;
  onLinked: (hook: (space: Space, linked: boolean) => void) => () => void; onUnlink: (space: Space, storage: StorageSlice) => void;
  onLibrary: (item: { id: string; type: ContentType }, inLibrary: boolean) => Promise<void>;
}) {
  type D = MediaSyncDeps<L, R, F>;
  let deps: D | undefined;
  const use = (): D => (deps ??= { storage: localStorage, getLink: cfg.getLink, liveLink: cfg.liveLink, flush: cfg.flush, pull: cfg.pull, now: Date.now });
  const usable = (link: L | undefined): link is L => !!link && !link.refused;
  const runner = createSyncRunner(async (of, looking, isActive) => {
    const d = use();
    if (!usable(await d.getLink(of)) || !isActive()) return;
    try {
      if (cfg.pendingCount(of, d.storage)) await d.flush(of);
      if (!looking || !isActive()) return;
      runner.markLooked(d.now());
      const link = await d.liveLink(of);
      if (link && isActive()) await d.pull(of, link, isActive);
    } catch (e) { console.warn(`${cfg.name}: could not be brought up to date`, e instanceof Error ? e.name : ""); }
  }, { onFocusLook: (at) => use().now() - at > cfg.lookEvery });
  const queue = async (ops: Op[]) => {
    if (runner.paused() || !ops.length) return;
    const d = use(), of = runner.space();
    if (!usable(await d.getLink(of)) || runner.paused() || runner.space() !== of) return;
    cfg.enqueue(of, ops, d.storage);
    await runner.sync();
  };
  cfg.onLinked((of, linked) => (linked ? void runner.sync(true) : cfg.onUnlink(of, use().storage)));
  onLibraryToggle((item, inLibrary) => void cfg.onLibrary(item, inLibrary));
  return {
    use, usable, space: runner.space, paused: runner.paused, setSpace: runner.setSpace, pause: runner.pause, sync: runner.sync, queue, setDeps: (d: D | undefined) => ((deps = d), runner.reset()),
    noteWatched: async (videos: { videoId: string; type: ContentType }[], watched: boolean) => {
      if (runner.paused()) return;
      const at = new Date(use().now()).toISOString();
      await queue(videos.flatMap(({ videoId, type }) => { const ref = cfg.refOf(videoId, type); return ref ? [(watched ? { list: "history", ref, extra: { watched_at: at } } : { list: "history", remove: true, ref }) as Op] : []; }));
    },
    rate: async (item: { id: string; type: ContentType }, rating: number | null) => {
      if (runner.paused()) return;
      const ref = cfg.refOf(item.id, item.type), d = use(), of = runner.space();
      if (!ref || ref.kind === "episode" || (rating !== null && !validRating10(rating)) || !usable(await d.getLink(of)) || runner.paused() || runner.space() !== of) return;
      cfg.keepRating(of, cfg.ratingId(item, ref), rating, d.storage);
      await queue([(rating === null ? { list: "ratings", remove: true, ref } : { list: "ratings", ref, extra: { rating, rated_at: new Date(d.now()).toISOString() } }) as Op]);
    },
    setWatchlist: async (of: Space, on: boolean, linkDeps: Pick<D, "getLink"> & { saveLink: (space: Space, link: L) => Promise<void> } = { getLink: use().getLink, saveLink: cfg.saveLink }) => {
      const link = await linkDeps.getLink(of);
      if (!link) return;
      const next: L = { ...link };
      if (on) next.watchlist = true; else delete next.watchlist;
      await linkDeps.saveLink(of, next);
      cfg.notifyLinkChanged();
      if (on) void runner.sync(true);
    },
  };
}

export const sameMediaRef = <R extends { kind: string; season?: number; number?: number }>(a: R, b: R, sameId: (x: R, y: R) => boolean): boolean =>
  a.kind === b.kind && sameId(a, b) && (a.kind !== "episode" || (a.season === b.season && a.number === b.number));

export function buildSyncBody<Ref extends { kind: "movie" | "show" | "episode"; season?: number; number?: number }, Ids>(
  items: { ref: Ref; extra?: Record<string, string | number> }[], idsOf: (ref: Ref) => Ids,
) {
  const movies: unknown[] = [];
  const shows = new Map<string, { ids: Ids; extra?: Record<string, string | number>; seasons?: Map<number, unknown[]>; episodes?: unknown[] }>();
  const show = (ids: Ids) => { const k = JSON.stringify(ids); return shows.get(k) ?? (shows.set(k, { ids }), shows.get(k)!); };
  for (const { ref, extra } of items) {
    const ids = idsOf(ref);
    if (ref.kind === "movie") movies.push({ ids, ...extra });
    else if (ref.kind === "show") Object.assign(show(ids), { extra });
    else {
      const s = show(ids), ep = { number: ref.number, ...extra };
      if (ref.season === undefined) (s.episodes ??= []).push(ep);
      else (s.seasons ??= new Map()).set(ref.season, [...(s.seasons.get(ref.season) ?? []), ep]);
    }
  }
  return { movies, shows: [...shows.values()].map(({ ids, extra, seasons, episodes }) => ({ ids, ...extra, ...(seasons ? { seasons: [...seasons].map(([number, eps]) => ({ number, episodes: eps })) } : {}), ...(episodes ? { episodes } : {}) })) };
}

export function collectSeasonEpisodes(
  seasons: unknown, opts: { id: string; name: string; tsKey: string; since?: number; fallbackTs?: number; kitsu?: boolean; minSeason?: number },
): Progress[] {
  if (!Array.isArray(seasons)) return [];
  const out: Progress[] = [];
  for (const s of seasons) {
    if (!isRecord(s) || !Array.isArray(s.episodes)) continue;
    const season = num(s.number);
    if (season === undefined || (opts.minSeason !== undefined && season < opts.minSeason)) continue;
    for (const e of s.episodes) {
      if (!isRecord(e)) continue;
      const episode = opts.minSeason !== undefined ? (num(e.number) ?? 0) : (positiveInt(e.number) ?? 0);
      if (episode < 1) continue;
      const rawAt = readTs(e[opts.tsKey]), at = Number.isFinite(rawAt) ? rawAt : (opts.fallbackTs ?? NaN);
      if (!(opts.since !== undefined ? at > opts.since : Number.isFinite(at))) continue;
      out.push(watchedProgress(opts.id, opts.kitsu ? `${opts.id}:${episode}` : `${opts.id}:${season}:${episode}`, "series", opts.name, at, opts.kitsu ? { episode } : { season, episode }));
    }
  }
  return out;
}

export const timeMoved = (now: string | undefined, before: string | undefined): boolean => (Date.parse(now ?? "") || 0) > (Date.parse(before ?? "") || 0);
export const latestIso = (times: (string | undefined)[]): string => times.reduce<string>((a, b) => ((Date.parse(b ?? "") || 0) > (Date.parse(a) || 0) ? (b ?? "") : a), "");
export const selectImportPlan = (preview: { library: LibraryItem[]; progress: Progress[] }, choice: ImportChoice) => ({ library: choice.library ? preview.library : [], progress: choice.watched ? preview.progress : [] });
export function mergeLibraryItem(map: Map<string, LibraryItem>, item: LibraryItem, keepEarliest = false) {
  const prev = map.get(item.id);
  if (!prev) map.set(item.id, item);
  else if (keepEarliest && item.addedAt < prev.addedAt) map.set(item.id, { ...item, name: prev.name || item.name, poster: prev.poster ?? item.poster });
}
export const watchedProgress = (metaId: string, videoId: string, type: ContentType, name: string, updatedAt: number, extra?: Partial<Progress>): Progress =>
  ({ metaId, videoId, type, name, position: 1, duration: 1, updatedAt, ...extra });
