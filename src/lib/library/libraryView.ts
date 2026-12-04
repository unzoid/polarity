import { storeLocal } from "../errors";
import { isRecord, storedJson } from "../parse";
import type { ContentType, Meta, Progress } from "../types";
import { yearOf } from "./_shared";

export type LibraryCollectionName = "saved" | "watched";
export type KindFilter = "all" | ContentType;
export type TitleStatus = "unstarted" | "progress" | "watched";
export type StatusFilter = "any" | TitleStatus;
export type LibrarySort = "added" | "title" | "year" | "watched" | "rating";
export type FilterPart = "kind" | "status" | "genre" | "decade" | "query";

export interface TitleFacts { year?: number; genres: string[]; rating?: number; lastEpisode?: string; }
export interface LibraryView { kind: KindFilter; status: StatusFilter; genre: string; decade: number; sort: LibrarySort; }
export interface LibraryFilters extends LibraryView { query: string; }
export interface Arranged<T> { items: T[]; undecided: number; }
export interface LibraryEntry<T> {
  item: T; id: string; type: ContentType; name: string;
  addedAt?: number; progress?: Progress; finished?: boolean; facts?: TitleFacts;
}

export const KIND_OPTIONS: { value: KindFilter; label: string }[] = [
  { value: "all", label: "All" }, { value: "movie", label: "Movies" }, { value: "series", label: "Shows" },
];
export const STATUS_LABELS: Record<StatusFilter, string> = {
  any: "Any Status", unstarted: "Not Started", progress: "In Progress", watched: "Watched",
};
export const SORT_LABELS: Record<LibrarySort, string> = {
  added: "Recently Added", title: "Title", year: "Release Year", watched: "Recently Watched", rating: "Rating",
};

export const statusesOf = (c: LibraryCollectionName): StatusFilter[] =>
  c === "saved" ? ["any", "unstarted", "progress", "watched"] : ["any", "progress", "watched"];
export const sortsOf = (c: LibraryCollectionName): LibrarySort[] =>
  c === "saved" ? ["added", "title", "year", "watched", "rating"] : ["watched", "title", "year", "rating"];
export const defaultView = (c: LibraryCollectionName): LibraryView => ({ kind: "all", status: "any", genre: "", decade: 0, sort: sortsOf(c)[0] });

export function factsOf(meta: Pick<Meta, "type" | "releaseInfo" | "imdbRating" | "genres" | "details" | "videos">, now = Date.now()): TitleFacts {
  const year = yearOf(meta.releaseInfo) ?? yearOf(meta.details?.released);
  const rating = meta.imdbRating ? Number.parseFloat(meta.imdbRating) : NaN;
  const genres: string[] = [];
  const rawGenres = meta.genres;
  if (rawGenres) {
    for (let i = 0; i < rawGenres.length; i++) {
      const g = rawGenres[i].trim();
      if (g && !genres.includes(g)) genres.push(g);
    }
  }
  const facts: TitleFacts = { genres };
  if (year && year > 1800) facts.year = year;
  if (Number.isFinite(rating) && rating > 0) facts.rating = rating;
  if (meta.type === "series" && meta.videos && meta.videos.length > 0) {
    // Scan backwards: episodes are usually chronological, so checking (season, episode) before
    // Date.parse skips date parsing on almost every earlier episode while preserving tie order.
    const videos = meta.videos;
    let bestSeason = 0;
    let bestEpisode = -Infinity;
    let bestId: string | undefined;
    for (let i = videos.length - 1; i >= 0; i--) {
      const v = videos[i];
      if (v.season <= 0) continue;
      if (v.season < bestSeason || (v.season === bestSeason && v.episode <= bestEpisode)) continue;
      if (v.released && !(Date.parse(v.released) <= now)) continue;
      bestSeason = v.season;
      bestEpisode = v.episode;
      bestId = v.id;
    }
    if (bestId !== undefined) facts.lastEpisode = bestId;
  }
  return facts;
}

export function statusOf(e: Pick<LibraryEntry<unknown>, "type" | "progress" | "finished" | "facts">): TitleStatus | undefined {
  if (!e.progress) return "unstarted";
  if (!e.finished) return "progress";
  if (e.type === "movie") return "watched";
  if (!e.facts) return undefined;
  return !e.facts.lastEpisode || e.facts.lastEpisode === e.progress.videoId ? "watched" : "progress";
}

const foldCache = new Map<string, string>();
export const foldText = (s: string) => {
  const hit = foldCache.get(s);
  if (hit !== undefined) return hit;
  const out = /[^\x00-\x7f]/.test(s) ? s.normalize("NFD").replace(/\p{M}/gu, "").toLocaleLowerCase() : s.toLowerCase();
  if (foldCache.size > 4000) foldCache.clear();
  foldCache.set(s, out);
  return out;
};

export const titleCollator = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });

const PARTS: FilterPart[] = ["kind", "status", "genre", "decade", "query"];
const EMPTY_FILTERS = { kind: "all", status: "any", genre: "", decade: 0, query: "" } as const;

export const activeParts = (f: LibraryFilters): FilterPart[] =>
  PARTS.filter((p) =>
    p === "kind" ? f.kind !== "all" : p === "status" ? f.status !== "any" : p === "genre" ? !!f.genre : p === "decade" ? !!f.decade : !!f.query.trim(),
  );

function makeChecker(f: LibraryFilters) {
  const genreLower = f.genre.toLowerCase();
  const queryWords = f.query ? foldText(f.query).split(/\s+/).filter(Boolean) : [];
  return (e: LibraryEntry<unknown>, p: FilterPart): boolean | undefined => {
    if (p === "kind") return f.kind === "all" || e.type === f.kind;
    if (p === "status") {
      const s = f.status === "any" ? f.status : statusOf(e);
      return s === undefined ? undefined : s === f.status;
    }
    if (p === "genre") return !genreLower ? true : e.facts ? e.facts.genres.some((g) => g.toLowerCase() === genreLower) : undefined;
    if (p === "decade") return !f.decade ? true : e.facts ? !!e.facts.year && e.facts.year >= f.decade && e.facts.year < f.decade + 10 : undefined;
    if (!queryWords.length) return true;
    const name = foldText(e.name);
    const year = e.facts?.year ? String(e.facts.year) : "";
    return queryWords.every((w) => name.includes(w) || w === year || !!e.facts?.genres.some((g) => foldText(g).includes(w)));
  };
}

function keep<T>(entries: LibraryEntry<T>[], f: LibraryFilters) {
  const parts = activeParts(f);
  if (parts.length === 0) return { shown: entries, undecided: 0 };
  const check = makeChecker(f);
  const shown: LibraryEntry<T>[] = [];
  let undecided = 0;
  for (let i = 0; i < entries.length; i++) {
    const e = entries[i];
    let unsure = false;
    let out = false;
    for (let j = 0; j < parts.length; j++) {
      const v = check(e, parts[j]);
      if (v === false) {
        out = true;
        break;
      }
      if (v === undefined) unsure = true;
    }
    if (!out) {
      shown.push(e);
      if (unsure) undecided++;
    }
  }
  return { shown, undecided };
}

/** Fast short-circuiting check: true as soon as any entry passes `f` with no undecided filter. */
function hasDecidedMatch(entries: LibraryEntry<unknown>[], f: LibraryFilters): boolean {
  const parts = activeParts(f);
  if (parts.length === 0) return entries.length > 0;
  const check = makeChecker(f);
  for (let i = 0; i < entries.length; i++) {
    const e = entries[i];
    let ok = true;
    for (let j = 0; j < parts.length; j++) {
      if (check(e, parts[j]) !== true) {
        ok = false;
        break;
      }
    }
    if (ok) return true;
  }
  return false;
}
const byTitle = (a: LibraryEntry<unknown>, b: LibraryEntry<unknown>) => titleCollator.compare(a.name, b.name);

function sortEntriesToItems<T>(entries: LibraryEntry<T>[], sort: LibrarySort): T[] {
  const n = entries.length;
  if (n === 0) return [];
  if (n === 1) return [entries[0].item];
  if (sort === "title") {
    const copy = entries.slice().sort(byTitle);
    const items = new Array<T>(n);
    for (let i = 0; i < n; i++) items[i] = copy[i].item;
    return items;
  }
  const indexed = new Array<{ e: LibraryEntry<T>; i: number; v: number | undefined }>(n);
  if (sort === "added") {
    for (let i = 0; i < n; i++) {
      const e = entries[i];
      indexed[i] = { e, i, v: e.addedAt ?? e.progress?.updatedAt };
    }
  } else if (sort === "watched") {
    for (let i = 0; i < n; i++) {
      const e = entries[i];
      indexed[i] = { e, i, v: e.progress ? e.progress.updatedAt : undefined };
    }
  } else if (sort === "year") {
    for (let i = 0; i < n; i++) {
      const e = entries[i];
      indexed[i] = { e, i, v: e.facts?.year };
    }
  } else {
    for (let i = 0; i < n; i++) {
      const e = entries[i];
      indexed[i] = { e, i, v: e.facts?.rating };
    }
  }
  const tieByIndex = sort === "added" || sort === "watched";
  indexed.sort((a, b) => {
    if (a.v === undefined || b.v === undefined) return a.v === b.v ? a.i - b.i : a.v === undefined ? 1 : -1;
    return b.v - a.v || (tieByIndex ? a.i - b.i : byTitle(a.e, b.e));
  });
  const items = new Array<T>(n);
  for (let i = 0; i < n; i++) items[i] = indexed[i].e.item;
  return items;
}

export function arrangeLibrary<T>(entries: LibraryEntry<T>[], f: LibraryFilters): Arranged<T> {
  const { shown, undecided } = keep(entries, f);
  return { items: sortEntriesToItems(shown, f.sort), undecided };
}

export function hidingParts(entries: LibraryEntry<unknown>[], f: LibraryFilters): FilterPart[] {
  const parts = activeParts(f);
  const alone = parts.filter((p) => hasDecidedMatch(entries, { ...f, [p]: EMPTY_FILTERS[p] }));
  return alone.length ? alone : parts;
}

export const clearFilters = (f: LibraryFilters): LibraryFilters => ({ ...f, ...EMPTY_FILTERS });

export function genreOptions(entries: LibraryEntry<unknown>[], keepGenre = ""): string[] {
  const seen = new Map<string, string>();
  for (let i = 0; i < entries.length; i++) {
    const genres = entries[i].facts?.genres;
    if (!genres) continue;
    for (let j = 0; j < genres.length; j++) {
      const g = genres[j];
      const low = g.toLowerCase();
      if (!seen.has(low)) seen.set(low, g);
    }
  }
  if (keepGenre) {
    const low = keepGenre.toLowerCase();
    if (!seen.has(low)) seen.set(low, keepGenre);
  }
  return [...seen.values()].sort((a, b) => a.localeCompare(b));
}

export function decadeOptions(entries: LibraryEntry<unknown>[], keepDecade = 0): number[] {
  const set = new Set<number>();
  for (let i = 0; i < entries.length; i++) {
    const y = entries[i].facts?.year;
    if (y) set.add(Math.floor(y / 10) * 10);
  }
  if (keepDecade) set.add(keepDecade);
  return [...set].sort((a, b) => b - a);
}

export const needsFacts = (f: LibraryView) => f.status !== "any" || !!f.genre || !!f.decade || f.sort === "year" || f.sort === "rating";

const viewKey = (c: LibraryCollectionName | "tv") => `polar.library.view.${c}`;

export function readLibraryView(c: LibraryCollectionName, storage: Pick<Storage, "getItem"> | undefined = globalThis.localStorage, key: LibraryCollectionName | "tv" = c): LibraryView {
  const d = defaultView(c);
  const v = storedJson(storage, viewKey(key));
  if (!isRecord(v)) return d;
  return {
    kind: KIND_OPTIONS.some((o) => o.value === v.kind) ? (v.kind as KindFilter) : d.kind,
    status: statusesOf(c).includes(v.status as StatusFilter) ? (v.status as StatusFilter) : d.status,
    genre: typeof v.genre === "string" && v.genre.length <= 60 ? v.genre : d.genre,
    decade: typeof v.decade === "number" && Number.isInteger(v.decade) && v.decade % 10 === 0 && v.decade >= 1800 && v.decade <= 2200 ? v.decade : d.decade,
    sort: sortsOf(c).includes(v.sort as LibrarySort) ? (v.sort as LibrarySort) : d.sort,
  };
}

export const saveLibraryView = (c: LibraryCollectionName | "tv", view: LibraryView, storage?: Pick<Storage, "setItem">) =>
  storeLocal(viewKey(c), JSON.stringify(view), storage);
