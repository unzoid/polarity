import { storeLocal } from "../errors";
import { isRecord, listOf, num, str, storedJson } from "../parse";
import { collectSeasonEpisodes, createRatingsStore, IMDB_RE, latestIso, mergeLibraryItem, paginate, readTs, selectImportPlan, spaceKey, timeMoved, validRating10, watchedProgress, type ImportChoice, type PullResult, type ServiceRatings, type StorageSlice } from "../syncCore/sync";
import type { LibraryItem, Progress } from "../types";
import { trakt, type TraktCaller } from "./api";
import { readTraktItem, videoIdOf } from "./items";
import type { TraktLink } from "./linking";
import { pendingTraktOps } from "./queue";

export type { PullResult };
export interface TraktSeen { watched: string; watchlist: string; rated: string }
export interface PullDeps { storage: StorageSlice; get: (path: string, caller: TraktCaller) => Promise<unknown>; importLibrary: (library: LibraryItem[], progress: Progress[], space?: string | null) => Promise<unknown>; isActive?: () => boolean }
export type TraktRatings = ServiceRatings;
export const validRating = validRating10;
export interface TraktImportPreview { library: LibraryItem[]; progress: Progress[]; listedFilms: number; listedShows: number; watchedFilms: number; watchedEpisodes: number; unlinked: number }
export type TraktImportChoice = ImportChoice;
export interface TraktImportDeps { get: (path: string, caller: TraktCaller) => Promise<unknown> }

export const traktSeenKey = spaceKey("polar.trakt.seen");
const traktGet = (path: string, caller: TraktCaller) => trakt("GET", path, undefined, caller);
export const realPullDeps = (importLibrary: PullDeps["importLibrary"], isActive?: () => boolean): PullDeps => ({ storage: localStorage, get: traktGet, importLibrary, isActive });
export const realTraktImportDeps = (): TraktImportDeps => ({ get: traktGet });

const ratingStore = createRatingsStore("trakt", IMDB_RE);
export const { key: traktRatingsKey, read: readRatings, get: traktRatings, onChange: onTraktRatings, keep: keepTraktRating, forget: forgetTraktRatings } = ratingStore;

export function ratingRow(v: unknown): [string, number] | undefined {
  if (!isRecord(v)) return undefined;
  const ref = readTraktItem(v), rating = num(v.rating);
  return !ref || ref.kind === "episode" || !validRating(rating) ? undefined : [ref.imdb, rating];
}

export async function pullRatings(space: string | null, caller: TraktCaller, get: (path: string, caller: TraktCaller) => Promise<unknown>, storage: StorageSlice) {
  const ratings: TraktRatings = {};
  for (const kind of ["movies", "shows"]) for (const row of listOf(await get(`/sync/ratings/${kind}`, caller), ratingRow)) ratings[row[0]] = row[1];
  return ratingStore.commit(space, storage, ratings, pendingTraktOps(space, storage), (op) => (op.ref.kind === "episode" ? undefined : op.ref.imdb));
}

export function readActivities(v: unknown): TraktSeen | undefined {
  if (!isRecord(v)) return undefined;
  const at = (kind: string, field: string) => (isRecord(v[kind]) ? str((v[kind] as Record<string, unknown>)[field]) : undefined);
  const watched = latestIso([at("movies", "watched_at"), at("episodes", "watched_at")]);
  const watchlist = latestIso([at("movies", "watchlisted_at"), at("shows", "watchlisted_at"), at("episodes", "watchlisted_at")]);
  const rated = latestIso([at("movies", "rated_at"), at("shows", "rated_at")]);
  return !watched && !watchlist && !rated && !str(v.all) ? undefined : { watched, watchlist, rated };
}

export const readSeen = (v: unknown): TraktSeen | undefined => isRecord(v) ? { watched: str(v.watched) ?? "", watchlist: str(v.watchlist) ?? "", rated: str(v.rated) ?? "" } : undefined;
const nameOf = (v: Record<string, unknown>, kind: "movie" | "show") => (isRecord(v[kind]) ? str((v[kind] as Record<string, unknown>).title) : undefined);

export function historyRow(v: unknown): Progress | undefined {
  if (!isRecord(v)) return undefined;
  const ref = readTraktItem(v), at = readTs(v.watched_at);
  if (!ref || ref.kind === "show" || !Number.isFinite(at)) return undefined;
  if (ref.kind === "movie") return watchedProgress(ref.imdb, videoIdOf(ref), "movie", nameOf(v, "movie") ?? ref.imdb, at);
  return watchedProgress(ref.imdb, videoIdOf(ref), "series", nameOf(v, "show") ?? ref.imdb, at, { season: ref.season, episode: ref.number, episodeTitle: isRecord(v.episode) ? str(v.episode.title) : undefined });
}

export function watchlistItem(v: unknown): LibraryItem | undefined {
  if (!isRecord(v)) return undefined;
  const type = str(v.type), listed = readTs(v.listed_at);
  if (!Number.isFinite(listed)) return undefined;
  const ref = type === "season" || type === "episode" ? readTraktItem({ type: "show", show: v.show }) : readTraktItem(v);
  if (!ref) return undefined;
  const isMovie = ref.kind === "movie";
  return { id: ref.imdb, type: isMovie ? "movie" : "series", name: nameOf(v, isMovie ? "movie" : "show") ?? ref.imdb, addedAt: listed };
}

export async function pullTrakt(space: string | null, link: TraktLink, deps: PullDeps): Promise<PullResult | null> {
  const active = () => !deps.isActive || deps.isActive();
  const caller = { token: link.token }, now = readActivities(await deps.get("/sync/last_activities", caller));
  if (!active()) return null;
  if (!now) return { watched: 0, listed: 0 };
  const seen = readSeen(storedJson(deps.storage, traktSeenKey(space)));
  const keep = (s: TraktSeen) => storeLocal(traktSeenKey(space), JSON.stringify(s), deps.storage);
  if (!seen || !traktRatings(space, deps.storage) || timeMoved(now.rated, seen.rated)) await pullRatings(space, caller, deps.get, deps.storage);
  if (!active()) return null;
  if (!seen) return (keep(now), null);
  const startAt = seen.watched ? `start_at=${encodeURIComponent(seen.watched)}&` : "";
  const progress = timeMoved(now.watched, seen.watched)
    ? await paginate(5, async (page) => {
        const items = await deps.get(`/sync/history?${startAt}page=${page}&limit=100`, caller);
        return { items: listOf(items, historyRow), more: Array.isArray(items) && items.length >= 100 };
      })
    : [];
  const library: LibraryItem[] = [];
  if (link.watchlist && timeMoved(now.watchlist, seen.watchlist)) {
    const since = Date.parse(seen.watchlist) || 0, items = await deps.get("/sync/watchlist?sort_by=added&sort_how=desc&limit=100&page=1", caller);
    for (const item of listOf(items, watchlistItem)) if (item.addedAt > since && !library.some((l) => l.id === item.id)) library.push(item);
  }
  if (!active()) return null;
  if (progress.length || library.length) await deps.importLibrary(library, progress, space);
  if (!active()) return null;
  keep({ watched: now.watched || seen.watched, watchlist: now.watchlist || seen.watchlist, rated: now.rated || seen.rated });
  return { watched: progress.length, listed: library.length };
}

export const forgetTraktSeen = (space: string | null, storage: Pick<Storage, "removeItem"> = localStorage) => storage.removeItem(traktSeenKey(space));

const imdbOf = (o: unknown) => readTraktItem({ type: "movie", movie: o })?.imdb;
const counted = (items: unknown) => (Array.isArray(items) ? items.length : 0);

export function watchedFilm(v: unknown): Progress | undefined {
  if (!isRecord(v)) return undefined;
  const imdb = imdbOf(v.movie), at = readTs(v.last_watched_at);
  return imdb && Number.isFinite(at) ? watchedProgress(imdb, imdb, "movie", nameOf(v, "movie") || imdb, at) : undefined;
}

export function watchedEpisodes(v: unknown): Progress[] {
  if (!isRecord(v)) return [];
  const imdb = imdbOf(v.show);
  return imdb ? collectSeasonEpisodes(v.seasons, { id: imdb, name: nameOf(v, "show") || imdb, tsKey: "last_watched_at", fallbackTs: readTs(v.last_watched_at), minSeason: 0 }) : [];
}

export async function readTraktImport(token: string, deps: TraktImportDeps = realTraktImportDeps()): Promise<TraktImportPreview> {
  const caller: TraktCaller = { token }, library = new Map<string, LibraryItem>();
  let unlinked = 0;
  await paginate(50, async (page) => {
    const items = await deps.get(`/sync/watchlist?sort_by=added&sort_how=asc&page=${page}&limit=100`, caller);
    const listed = listOf(items, watchlistItem);
    unlinked += counted(items) - listed.length;
    for (const item of listed) mergeLibraryItem(library, item, true);
    return { items: [], more: counted(items) >= 100 };
  });
  const [films, shows] = [await deps.get("/sync/watched/movies", caller), await deps.get("/sync/watched/shows", caller)];
  const filmRows = listOf(films, watchedFilm), showList: unknown[] = Array.isArray(shows) ? shows : [];
  unlinked += counted(films) - filmRows.length + showList.filter((s) => !isRecord(s) || !imdbOf(s.show)).length;
  const progress = [...filmRows, ...showList.flatMap(watchedEpisodes)];
  const items = [...library.values()], listedFilms = items.filter((i) => i.type === "movie").length;
  return { library: items, progress, listedFilms, listedShows: items.length - listedFilms, watchedFilms: filmRows.length, watchedEpisodes: progress.length - filmRows.length, unlinked };
}
export const planTraktImport = selectImportPlan;
