import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useReducer, useRef } from "react";
import { catalogBound, getViewingLimit, keepWithinLimit, useViewingLimit } from "./viewingLimit";
import { api } from "../api";
import { keys, useCatalog, useContinueWatching, useLibrary, useWatchHistory } from "../net/queries";
import type { ContentType, MetaPreview, Progress } from "../types";
import type { Route } from "../router";
import { watchedFraction } from "../library/watched";
import { tasteGenreRank, type TasteProfile } from "./taste";

export type Shape = "poster" | "landscape";
export type Shelf =
  | { kind: "catalog"; type: ContentType; id: string; genre?: string; title: string; shape: Shape }
  | { kind: "because"; type: ContentType; seed: string; title: string; shape: Shape };

export const shelfKey = (s: Shelf) => (s.kind === "catalog" ? keys.catalog(s.type, s.id, s.genre) : keys.recommend(s.type, s.seed));
export const shelfRoute = (s: Shelf): Route | undefined =>
  s.kind === "catalog" ? { name: "discover", type: s.type, catalog: s.id, genre: s.genre } : undefined;

const GENRE_SPECS: readonly (readonly [ContentType, string, string])[] = [
  ["movie", "Action", "Action & Adventure"], ["movie", "Sci-Fi", "Sci-Fi Movies"], ["movie", "Animation", "Animated Movies"],
  ["movie", "Comedy", "Comedy Movies"], ["movie", "Horror", "Horror Movies"], ["movie", "Thriller", "Thrillers"],
  ["movie", "Romance", "Romance Movies"], ["movie", "Crime", "Crime Movies"], ["movie", "Fantasy", "Fantasy Movies"],
  ["movie", "Documentary", "Documentaries"], ["series", "Comedy", "Comedy Series"], ["series", "Crime", "Crime Series"],
  ["series", "Drama", "Drama Series"], ["series", "Sci-Fi", "Sci-Fi & Fantasy Series"], ["series", "Animation", "Animated Series"],
  ["series", "Mystery", "Mystery Series"], ["series", "Documentary", "Docuseries"],
];
export const GENRES: { type: ContentType; genre: string; title: string }[] = GENRE_SPECS.map(([type, genre, title]) => ({ type, genre, title }));

function dailyNoise(day: number, key: string) {
  let h = 2166136261 ^ day;
  for (let i = 0; i < key.length; i++) h = Math.imul(h ^ key.charCodeAt(i), 16777619);
  return (h >>> 0) / 4294967296;
}

export interface Seed { type: ContentType; id: string; name: string; source?: "watched" | "saved" }

export function todaysShelves(seeds: Seed[], taste?: TasteProfile): Shelf[] {
  const day = Math.floor(Date.now() / 86_400_000);
  const genres = [...GENRES].sort(
    (a, b) => tasteGenreRank(a.type, a.genre, taste, dailyNoise(day, a.type + a.genre)) - tasteGenreRank(b.type, b.genre, taste, dailyNoise(day, b.type + b.genre)),
  );
  const genre = (i: number, shape: Shape): Shelf => ({ kind: "catalog", id: "popular", shape, ...genres[i] });
  const cat = (type: ContentType, id: string, title: string, shape: Shape): Shelf => ({ kind: "catalog", type, id, title, shape });
  const because = (i: number, shape: Shape): Shelf[] =>
    seeds[i]
      ? [{ kind: "because", type: seeds[i].type, seed: seeds[i].id, title: `${seeds[i].source === "saved" ? "Because you saved" : "Because you watched"} ${seeds[i].name}`, shape }]
      : [];

  return [
    ...because(0, "landscape"), cat("series", "trending", "Trending Series", "landscape"), cat("movie", "new", "New Movies", "poster"),
    genre(0, "landscape"), cat("series", "popular", "Popular Series", "poster"), ...because(1, "landscape"),
    cat("movie", "popular", "Popular Movies", "poster"), genre(1, "landscape"), cat("movie", "gems", "Hidden Gems", "poster"),
    genre(2, "landscape"), cat("series", "new", "New Series", "poster"), genre(3, "landscape"),
    cat("movie", "classics", "Classic Movies", "poster"), cat("series", "top_rated", "Top Rated Series", "landscape"), genre(4, "poster"),
    cat("series", "gems", "Hidden Gem Series", "landscape"), cat("movie", "top_rated", "Top Rated Movies", "poster"),
    genre(5, "landscape"), cat("series", "classics", "Classic Series", "poster"),
  ];
}

function sameSeeds(a: Seed[], b: Seed[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i].id !== b[i].id || a[i].type !== b[i].type || a[i].name !== b[i].name || a[i].source !== b[i].source) return false;
  }
  return true;
}

export function useSeeds(): Seed[] {
  const { data: watching } = useContinueWatching(), { data: history } = useWatchHistory(), { data: library } = useLibrary();
  const prevRef = useRef<Seed[]>([]);
  return useMemo(() => {
    // O(N) top-2 selection without allocating or sorting full activity/library arrays.
    let best1: Progress | undefined;
    let best2: Progress | undefined;
    const considerActivity = (list?: readonly Progress[]) => {
      if (!list) return;
      for (let i = 0; i < list.length; i++) {
        const p = list[i];
        if (best1 && p.metaId === best1.metaId) {
          if (p.updatedAt > best1.updatedAt) best1 = p;
          continue;
        }
        if (best2 && p.metaId === best2.metaId) {
          if (p.updatedAt > best2.updatedAt) {
            if (p.updatedAt > best1!.updatedAt) {
              best2 = best1;
              best1 = p;
            } else {
              best2 = p;
            }
          }
          continue;
        }
        if (!best1 || p.updatedAt > best1.updatedAt) {
          best2 = best1;
          best1 = p;
        } else if (!best2 || p.updatedAt > best2.updatedAt) {
          best2 = p;
        }
      }
    };
    considerActivity(watching);
    considerActivity(history);

    const out: Seed[] = [];
    if (best1) out.push({ type: best1.type, id: best1.metaId, name: best1.name, source: "watched" });
    if (best2) out.push({ type: best2.type, id: best2.metaId, name: best2.name, source: "watched" });

    if (out.length < 2 && library?.length) {
      let lib1: (typeof library)[number] | undefined;
      let lib2: (typeof library)[number] | undefined;
      const taken = out[0]?.id;
      for (let i = 0; i < library.length; i++) {
        const l = library[i];
        if (l.id === taken) continue;
        if (lib1 && l.id === lib1.id) {
          if (l.addedAt > lib1.addedAt) lib1 = l;
          continue;
        }
        if (lib2 && l.id === lib2.id) {
          if (l.addedAt > lib2.addedAt) {
            if (l.addedAt > lib1!.addedAt) {
              lib2 = lib1;
              lib1 = l;
            } else {
              lib2 = l;
            }
          }
          continue;
        }
        if (!lib1 || l.addedAt > lib1.addedAt) {
          lib2 = lib1;
          lib1 = l;
        } else if (!lib2 || l.addedAt > lib2.addedAt) {
          lib2 = l;
        }
      }
      if (lib1 && out.length < 2) out.push({ type: lib1.type, id: lib1.id, name: lib1.name, source: "saved" });
      if (lib2 && out.length < 2) out.push({ type: lib2.type, id: lib2.id, name: lib2.name, source: "saved" });
    }

    if (sameSeeds(prevRef.current, out)) return prevRef.current;
    prevRef.current = out;
    return out;
  }, [watching, history, library]);
}

const sameSet = (a: Set<string>, b: Set<string>) => a.size === b.size && [...a].every((x) => b.has(x));

const shelfKeyId = (k: readonly unknown[]) => `${String(k[0])}\0${String(k[1] ?? "")}\0${String(k[2] ?? "")}\0${String(k[3] ?? "")}`;
export function useShownAbove(shelves: Shelf[], top: MetaPreview[]) {
  const qc = useQueryClient();
  const [version, bump] = useReducer((n: number) => n + 1, 0);
  const prevRef = useRef<Set<string>[]>([]);
  const activeKeysRef = useRef<Set<string>>(new Set());
  activeKeysRef.current = useMemo(() => {
    const set = new Set<string>();
    for (let i = 0; i < shelves.length; i++) set.add(shelfKeyId(shelfKey(shelves[i])));
    return set;
  }, [shelves]);

  useEffect(() => {
    let pending = false;
    return qc.getQueryCache().subscribe((e) => {
      if (e.type !== "updated" || e.action.type !== "success") return;
      const root = e.query.queryKey[0];
      if (root !== "catalog" && root !== "recommend") return;
      if (!activeKeysRef.current.has(shelfKeyId(e.query.queryKey))) return;
      if (!pending) {
        pending = true;
        queueMicrotask(() => { pending = false; bump(); });
      }
    });
  }, [qc]);

  return useMemo(() => {
    void version;
    const shown = new Set<string>();
    for (let i = 0; i < top.length; i++) shown.add(top[i].id);
    const prev = prevRef.current;
    let changed = prev.length !== shelves.length;
    const next = new Array<Set<string>>(shelves.length);
    for (let i = 0; i < shelves.length; i++) {
      const s = shelves[i];
      const prevSet = prev[i];
      const above = prevSet && sameSet(prevSet, shown) ? prevSet : new Set(shown);
      if (above !== prevSet) changed = true;
      next[i] = above;
      const list = qc.getQueryData<MetaPreview[]>(shelfKey(s));
      if (list) for (let j = 0; j < list.length; j++) shown.add(list[j].id);
    }
    if (!changed) return prev;
    prevRef.current = next;
    return next;
  }, [shelves, top, version, qc]);
}

export function useFeatured() {
  const qc = useQueryClient(), viewing = useViewingLimit();
  return useQuery({
    queryKey: keys.featured,
    queryFn: async () => {
      const fetchTrending = (type: ContentType) =>
        qc.fetchQuery({ queryKey: keys.catalog(type, "trending", undefined), queryFn: () => api.catalog(type, "trending", 0, undefined, catalogBound(type)) });
      const [series, movies] = await Promise.all([fetchTrending("series"), fetchTrending("movie")]);
      const limit = getViewingLimit();
      const pick = (list: MetaPreview[]) => keepWithinLimit(list, limit).filter((m) => m.background && m.description).slice(0, 4);
      const s = pick(series), m = pick(movies);
      return s.flatMap((item, i) => (m[i] ? [item, m[i]] : [item])).slice(0, 7);
    },
    select: useCallback((list: MetaPreview[]) => keepWithinLimit(list, viewing), [viewing]),
  });
}

export function trendingPicks(series?: MetaPreview[], movies?: MetaPreview[], skip: MetaPreview[] = [], size = 12) {
  const skipIds = new Set(skip.map((f) => f.id));
  const usable = (list?: MetaPreview[]) => (list ?? []).filter((m) => m.poster && m.background && !skipIds.has(m.id));
  const s = usable(series), m = usable(movies), out: MetaPreview[] = [];
  for (let i = 0; out.length < size && (i < s.length || i < m.length); i++) {
    if (s[i]) out.push(s[i]);
    if (m[i] && out.length < size) out.push(m[i]);
  }
  return out;
}

export const useTrending = () => ({ series: useCatalog("series", "trending").data, movies: useCatalog("movie", "trending").data });

const progressPreviewCache = new WeakMap<Progress, MetaPreview>();

/** A watch-history entry as a title card (memoized per Progress snapshot for PosterCard stability). */
export const progressItem = (p: Progress): MetaPreview => {
  let hit = progressPreviewCache.get(p);
  if (!hit) {
    hit = { id: p.metaId, type: p.type, name: p.name, background: p.background, poster: p.poster };
    progressPreviewCache.set(p, hit);
  }
  return hit;
};
export const progressFraction = (p: Progress) => (!p.duration ? 0 : p.position / p.duration >= watchedFraction() ? 1 : p.position / p.duration);
