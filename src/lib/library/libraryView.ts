import { storeLocal } from "../errors";
import { isRecord, storedJson } from "../parse";
import type { ContentType, Meta, Progress } from "../types";
import { bySeasonEpisode, yearOf } from "./_shared";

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
  const rating = Number.parseFloat(meta.imdbRating ?? "");
  const facts: TitleFacts = { genres: [...new Set((meta.genres ?? []).map((g) => g.trim()).filter(Boolean))] };
  if (year && year > 1800) facts.year = year;
  if (Number.isFinite(rating) && rating > 0) facts.rating = rating;
  if (meta.type === "series") {
    const aired = (meta.videos ?? []).filter((v) => v.season > 0 && (!v.released || new Date(v.released).getTime() <= now)).sort(bySeasonEpisode);
    if (aired.length) facts.lastEpisode = aired.at(-1)!.id;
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

function keep<T>(entries: LibraryEntry<T>[], f: LibraryFilters) {
  const parts = activeParts(f);
  const genreLower = f.genre.toLowerCase();
  const queryWords = f.query ? foldText(f.query).split(/\s+/).filter(Boolean) : [];
  const check = (e: LibraryEntry<unknown>, p: FilterPart): boolean | undefined => {
    if (p === "kind") return f.kind === "all" || e.type === f.kind;
    if (p === "status") {
      const s = f.status === "any" ? f.status : statusOf(e);
      return s === undefined ? undefined : s === f.status;
    }
    if (p === "genre") return !genreLower ? true : e.facts ? e.facts.genres.some((g) => g.toLowerCase() === genreLower) : undefined;
    if (p === "decade") return !f.decade ? true : e.facts ? !!e.facts.year && e.facts.year >= f.decade && e.facts.year < f.decade + 10 : undefined;
    if (!queryWords.length) return true;
    const [name, year] = [foldText(e.name), e.facts?.year ? String(e.facts.year) : ""];
    return queryWords.every((w) => name.includes(w) || w === year || !!e.facts?.genres.some((g) => foldText(g).includes(w)));
  };
  const shown: LibraryEntry<T>[] = [];
  let undecided = 0;
  for (const e of entries) {
    let unsure = false;
    const ok = parts.every((p) => {
      const v = check(e, p);
      if (v === undefined) unsure = true;
      return v !== false;
    });
    if (ok) {
      shown.push(e);
      if (unsure) undecided++;
    }
  }
  return { shown, undecided };
}

const byTitle = (a: LibraryEntry<unknown>, b: LibraryEntry<unknown>) => titleCollator.compare(a.name, b.name);
const SORT_VALUE: Record<Exclude<LibrarySort, "title">, (e: LibraryEntry<unknown>) => number | undefined> = {
  added: (e) => e.addedAt ?? e.progress?.updatedAt,
  watched: (e) => e.progress?.updatedAt,
  year: (e) => e.facts?.year,
  rating: (e) => e.facts?.rating,
};

function sortEntries<T>(entries: LibraryEntry<T>[], sort: LibrarySort): LibraryEntry<T>[] {
  if (sort === "title") return [...entries].sort(byTitle);
  const val = SORT_VALUE[sort];
  return entries
    .map((e, i) => ({ e, i, v: val(e) }))
    .sort((a, b) =>
      a.v === undefined || b.v === undefined
        ? a.v === b.v ? a.i - b.i : a.v === undefined ? 1 : -1
        : b.v - a.v || (sort === "added" || sort === "watched" ? a.i - b.i : byTitle(a.e, b.e)),
    )
    .map((x) => x.e);
}

export function arrangeLibrary<T>(entries: LibraryEntry<T>[], f: LibraryFilters): Arranged<T> {
  const { shown, undecided } = keep(entries, f);
  return { items: sortEntries(shown, f.sort).map((e) => e.item), undecided };
}

export function hidingParts(entries: LibraryEntry<unknown>[], f: LibraryFilters): FilterPart[] {
  const parts = activeParts(f);
  const alone = parts.filter((p) => {
    const { shown, undecided } = keep(entries, { ...f, [p]: EMPTY_FILTERS[p] });
    return shown.length - undecided > 0;
  });
  return alone.length ? alone : parts;
}

export const clearFilters = (f: LibraryFilters): LibraryFilters => ({ ...f, ...EMPTY_FILTERS });

export function genreOptions(entries: LibraryEntry<unknown>[], keepGenre = ""): string[] {
  const seen = new Map<string, string>();
  for (const g of [...entries.flatMap((e) => e.facts?.genres ?? []), ...(keepGenre ? [keepGenre] : [])]) {
    if (!seen.has(g.toLowerCase())) seen.set(g.toLowerCase(), g);
  }
  return [...seen.values()].sort((a, b) => a.localeCompare(b));
}

export const decadeOptions = (entries: LibraryEntry<unknown>[], keepDecade = 0): number[] =>
  [...new Set([...entries.flatMap((e) => (e.facts?.year ? [Math.floor(e.facts.year / 10) * 10] : [])), ...(keepDecade ? [keepDecade] : [])])].sort((a, b) => b - a);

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
