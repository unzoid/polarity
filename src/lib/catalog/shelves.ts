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

export function useSeeds(): Seed[] {
  const { data: watching } = useContinueWatching(), { data: history } = useWatchHistory(), { data: library } = useLibrary();
  return useMemo(() => {
    const activity = [...(watching ?? []), ...(history ?? [])].sort((a, b) => b.updatedAt - a.updatedAt);
    const candidates: Seed[] = [
      ...activity.map((p) => ({ type: p.type, id: p.metaId, name: p.name, source: "watched" as const })),
      ...[...(library ?? [])].sort((a, b) => b.addedAt - a.addedAt).map((l) => ({ type: l.type, id: l.id, name: l.name, source: "saved" as const })),
    ];
    const seen = new Set<string>();
    return candidates.filter((s) => !seen.has(s.id) && seen.add(s.id)).slice(0, 2);
  }, [watching, history, library]);
}

const sameSet = (a: Set<string>, b: Set<string>) => a.size === b.size && [...a].every((x) => b.has(x));

export function useShownAbove(shelves: Shelf[], top: MetaPreview[]) {
  const qc = useQueryClient();
  const [version, bump] = useReducer((n: number) => n + 1, 0);
  const prevRef = useRef<Set<string>[]>([]);
  useEffect(() => {
    let pending = false;
    return qc.getQueryCache().subscribe((e) => {
      const root = e.query.queryKey[0];
      if (e.type === "updated" && e.action.type === "success" && (root === "catalog" || root === "recommend") && !pending) {
        pending = true;
        queueMicrotask(() => { pending = false; bump(); });
      }
    });
  }, [qc]);
  return useMemo(() => {
    void version;
    const shown = new Set(top.map((m) => m.id)), prev = prevRef.current;
    const next = shelves.map((s, i) => {
      const above = prev[i] && sameSet(prev[i], shown) ? prev[i] : new Set(shown);
      for (const m of qc.getQueryData<MetaPreview[]>(shelfKey(s)) ?? []) shown.add(m.id);
      return above;
    });
    return (prevRef.current = next);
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
export const progressItem = (p: Progress): MetaPreview => ({ id: p.metaId, type: p.type, name: p.name, background: p.background, poster: p.poster });
export const progressFraction = (p: Progress) => (!p.duration ? 0 : p.position / p.duration >= watchedFraction() ? 1 : p.position / p.duration);
