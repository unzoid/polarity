import { useQueries, useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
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

const HISTORY_STALE = 60_000, NO_HISTORY: Progress[] = [];
const pluckData = <T>(results: { data?: T }[]) => results.map((r) => r.data);

export function useWatchedIds(enabled: boolean): ReadonlySet<string> {
  const { data: history = NO_HISTORY } = useQuery({ queryKey: keys.history, queryFn: api.watchHistory, staleTime: HISTORY_STALE, enabled });
  const { movies, series } = useMemo(() => watchedCandidates(enabled ? history : NO_HISTORY), [enabled, history]);
  const metas = useQueries({ queries: series.map((s) => metaQuery(s.type, s.id)), combine: pluckData });
  const progress = useQueries({
    queries: series.map((s) => ({ queryKey: keys.progress(s.id), queryFn: () => api.progressFor(s.id), staleTime: HISTORY_STALE })),
    combine: pluckData,
  });
  return useMemo(() => {
    if (!enabled) return NONE;
    const out = new Set(movies);
    series.forEach((s, i) => { if (metas[i] && progress[i] && showFinished(metas[i]!, progress[i])) out.add(s.id); });
    return out;
  }, [enabled, movies, series, metas, progress]);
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
