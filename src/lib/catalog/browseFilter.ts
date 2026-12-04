import { QueriesObserver, QueryObserver, type QueryClient, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useMemo, useSyncExternalStore } from "react";
import { api } from "../api";
import { useHiddenIds } from "../library/hiddenTitles";
import { isWatched, showEntries } from "../library/watched";
import { keys, metaQuery, useCatalog } from "../net/queries";
import { usePref } from "../settings/prefs";
import { catalogBound, keepWithinLimit, useViewingLimit } from "./viewingLimit";
import type { ContentType, Meta, MetaPreview, Progress } from "../types";

export interface BrowseRules { hidden: ReadonlySet<string>; watched: ReadonlySet<string> }

const NONE: ReadonlySet<string> = new Set();
export const NO_RULES: BrowseRules = { hidden: NONE, watched: NONE };
export const rulesActive = (r: BrowseRules) => r.hidden.size > 0 || r.watched.size > 0;
export const SERIES_CHECKED = 40;
export const TOP_UP_BELOW = 12;

export function browseVisible<T extends { id: string }>(items: T[] | undefined, rules: BrowseRules): T[] | undefined {
  if (!items || !rulesActive(rules)) return items;
  const out = items.filter((m) => !rules.hidden.has(m.id) && !rules.watched.has(m.id));
  return out.length === items.length ? items : out;
}

export function watchedCandidates(history: readonly Progress[]): { movies: Set<string>; series: { id: string; type: ContentType }[] } {
  const movies = new Set<string>(), series: { id: string; type: ContentType }[] = [];
  for (const p of history) {
    if (!isWatched(p.position, p.duration)) continue;
    if (p.type === "movie") movies.add(p.metaId);
    else if (series.length < SERIES_CHECKED) series.push({ id: p.metaId, type: p.type });
  }
  return { movies, series };
}

export function showFinished(meta: Meta, progress: Progress[] | undefined): boolean {
  const entries = showEntries(meta, progress);
  return entries.length > 0 && entries.every((p) => isWatched(p.position, p.duration));
}

const HISTORY_STALE = 60_000;
const NO_HISTORY: Progress[] = [];
const NOOP_UNSUB = () => {};
const GET_NONE = () => NONE;

function sameSet(a: ReadonlySet<string>, b: ReadonlySet<string>): boolean {
  if (a.size !== b.size) return false;
  for (const x of a) if (!b.has(x)) return false;
  return true;
}

/**
 * Shared ref-counted watched-ID coordinator per QueryClient: collapses up to 20x duplicate
 * `useWatchedIds()` observers across Home/TV/Desk shelves into ONE shared history + meta + progress
 * subscription (0 observers when `hideWatched` is off, at most 81 app-wide when on).
 */
class WatchedStore {
  private listeners = new Set<() => void>();
  private snapshot: ReadonlySet<string> = NONE;
  private active = false;
  private starting = false;
  private historyObs?: QueryObserver<Progress[]>;
  private metaObs?: QueriesObserver<Meta[]>;
  private progressObs?: QueriesObserver<Progress[][]>;
  private unsubs: (() => void)[] = [];
  private movies = new Set<string>();
  private series: { id: string; type: ContentType }[] = [];
  private seriesKey = "";
  private metas: (Meta | undefined)[] = [];
  private progresses: (Progress[] | undefined)[] = [];

  constructor(private readonly qc: QueryClient) {}

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    if (!this.active) this.start();
    return () => {
      this.listeners.delete(listener);
      if (this.listeners.size === 0) this.stop();
    };
  }

  getSnapshot(): ReadonlySet<string> {
    return this.snapshot;
  }

  private start() {
    this.active = true;
    this.starting = true;
    const historyObs = new QueryObserver<Progress[]>(this.qc, {
      queryKey: keys.history,
      queryFn: api.watchHistory,
      staleTime: HISTORY_STALE,
    });
    const metaObs = new QueriesObserver<Meta[]>(this.qc, []);
    const progressObs = new QueriesObserver<Progress[][]>(this.qc, []);
    this.historyObs = historyObs;
    this.metaObs = metaObs;
    this.progressObs = progressObs;

    this.unsubs = [
      historyObs.subscribe((res) => this.applyHistory(res.data)),
      metaObs.subscribe((results) => {
        this.metas = results.map((r) => r.data as Meta | undefined);
        this.recompute();
      }),
      progressObs.subscribe((results) => {
        this.progresses = results.map((r) => r.data as Progress[] | undefined);
        this.recompute();
      }),
    ];
    this.applyHistory(historyObs.getCurrentResult().data);
    this.starting = false;
  }

  private applyHistory(history: Progress[] | undefined) {
    const { movies, series } = watchedCandidates(history ?? NO_HISTORY);
    this.movies = movies;
    this.series = series;
    const nextKey = series.map((s) => `${s.type}:${s.id}`).join("\0");
    if (nextKey !== this.seriesKey) {
      this.seriesKey = nextKey;
      this.metaObs?.setQueries(series.map((s) => metaQuery(s.type, s.id)));
      this.progressObs?.setQueries(
        series.map((s) => ({ queryKey: keys.progress(s.id), queryFn: () => api.progressFor(s.id), staleTime: HISTORY_STALE })),
      );
      this.metas = (this.metaObs?.getCurrentResult() ?? []).map((r) => r.data as Meta | undefined);
      this.progresses = (this.progressObs?.getCurrentResult() ?? []).map((r) => r.data as Progress[] | undefined);
    }
    this.recompute();
  }

  private recompute() {
    const out = new Set(this.movies);
    for (let i = 0; i < this.series.length; i++) {
      const meta = this.metas[i];
      const prog = this.progresses[i];
      if (meta && prog && showFinished(meta, prog)) out.add(this.series[i].id);
    }
    const next: ReadonlySet<string> = out.size ? out : NONE;
    if (sameSet(this.snapshot, next)) return;
    this.snapshot = next;
    if (!this.starting) {
      for (const l of this.listeners) l();
    }
  }

  private stop() {
    if (!this.active) return;
    this.active = false;
    for (const unsub of this.unsubs) unsub();
    this.unsubs = [];
    this.historyObs?.destroy();
    this.metaObs?.destroy();
    this.progressObs?.destroy();
    this.historyObs = undefined;
    this.metaObs = undefined;
    this.progressObs = undefined;
    this.seriesKey = "";
    this.metas = [];
    this.progresses = [];
    this.movies = new Set();
    this.series = [];
  }
}

const watchedStores = new WeakMap<QueryClient, WatchedStore>();
function getWatchedStore(qc: QueryClient): WatchedStore {
  let store = watchedStores.get(qc);
  if (!store) {
    store = new WatchedStore(qc);
    watchedStores.set(qc, store);
  }
  return store;
}

/** The ids of the titles the profile has watched; empty while "Hide watched titles" is off. */
export function useWatchedIds(enabled: boolean): ReadonlySet<string> {
  const qc = useQueryClient();
  const store = enabled ? getWatchedStore(qc) : undefined;
  const sub = useCallback((listener: () => void) => (store ? store.subscribe(listener) : NOOP_UNSUB), [store]);
  const snap = useCallback(() => (store ? store.getSnapshot() : NONE), [store]);
  return useSyncExternalStore(sub, snap, GET_NONE);
}

export function useBrowseRules(): BrowseRules {
  const hidden = useHiddenIds(), watched = useWatchedIds(usePref("hideWatched"));
  return useMemo(() => (hidden.size || watched.size ? { hidden, watched } : NO_RULES), [hidden, watched]);
}

export function useBrowseVisible<T extends MetaPreview>(items: T[] | undefined): T[] | undefined {
  const rules = useBrowseRules();
  return useMemo(() => browseVisible(items, rules), [items, rules]);
}

export function useBrowseShelf(items: MetaPreview[] | undefined, more?: { type: ContentType; id: string; genre?: string }): MetaPreview[] | undefined {
  const rules = useBrowseRules(), viewing = useViewingLimit();
  const visible = useMemo(() => browseVisible(items, rules), [items, rules]);
  const skip = items?.length ?? 0;
  const short = !!more && skip > 0 && rulesActive(rules) && (visible?.length ?? 0) < TOP_UP_BELOW;
  const { data: next } = useQuery({
    queryKey: [...keys.catalog(more?.type ?? "movie", more?.id ?? "", more?.genre), "more", skip],
    queryFn: () => api.catalog(more!.type, more!.id, skip, more!.genre, catalogBound(more!.type)),
    enabled: short,
  });
  return useMemo(() => {
    if (!short || !next?.length || !visible) return visible;
    const seen = new Set(items!.map((m) => m.id));
    return [...visible, ...(browseVisible(keepWithinLimit(next.filter((m) => !seen.has(m.id)), viewing), rules) ?? [])];
  }, [short, next, visible, items, rules, viewing]);
}

export function useBrowseFeatured(featured: MetaPreview[] | undefined): MetaPreview[] | undefined {
  const rules = useBrowseRules();
  const visible = useMemo(() => browseVisible(featured, rules), [featured, rules]);
  const short = rulesActive(rules) && !!visible && visible.length < 3;
  const series = useCatalog("series", "trending", undefined, short), movies = useCatalog("movie", "trending", undefined, short);
  return useMemo(() => {
    if (!short || !visible) return visible;
    const have = new Set(visible.map((m) => m.id));
    const fit = (list?: MetaPreview[]) => (browseVisible(list, rules) ?? []).filter((m) => m.background && m.description && !have.has(m.id));
    const s = fit(series.data), m = fit(movies.data);
    return [...visible, ...s.flatMap((item, i) => (m[i] ? [item, m[i]] : [item]))].slice(0, 7);
  }, [short, visible, series.data, movies.data, rules]);
}
