import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef, useSyncExternalStore } from "react";
import { api } from "../lib/api";
import {
  browseVisible, catalogBound, keepWithinLimit, NO_RULES, pickForMe, rulesActive, shelfKey, todaysShelves,
  TOP_UP_BELOW, useBrowseRules, useFeatured, useHomeCatalogs, useListable, useSeeds, useShownAbove,
  useTasteProfile, useViewingLimit, type BrowseRules, type Shelf as HomeShelf,
} from "../lib/catalog";
import { useT } from "../lib/i18n";
import { keys, useCatalog, useContinueWatching, useRecommend, useSettings, useWatchHistory } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { MetaPreview } from "../lib/types";

const NO_TITLES: MetaPreview[] = [];
const MIN_FRESH = 6;
const FEATURED_MIN = 3;
const FEATURED_MAX = 7;

// Shared rules published by the active Home feed so every shelf reuses ONE useBrowseRules()
// subscription instead of mounting up to 20x duplicate useWatchedIds() query observers (up to 1,600 queries).
let sharedBrowseRules: BrowseRules = NO_RULES;
const browseRuleListeners = new Set<() => void>();
const subscribeSharedRules = (listener: () => void) => {
  browseRuleListeners.add(listener);
  return () => {
    browseRuleListeners.delete(listener);
  };
};
const getSharedRules = () => sharedBrowseRules;

export function useWatchedIds() {
  const { data: watching } = useContinueWatching();
  const { data: history } = useWatchHistory();
  return useMemo(() => {
    const out = new Set<string>();
    if (watching) for (let i = 0; i < watching.length; i++) out.add(watching[i].metaId);
    if (history) for (let i = 0; i < history.length; i++) out.add(history[i].metaId);
    return out;
  }, [watching, history]);
}

export function useHomeFeed() {
  // Single hoisted browse-rules subscription shared across featured, addon rows, and all shelves.
  const rules = useBrowseRules();
  // Publish immediately so newly mounted shelf children read the current rules on their first render,
  // and notify already-mounted subscribers after commit.
  if (sharedBrowseRules !== rules) sharedBrowseRules = rules;
  useEffect(() => {
    sharedBrowseRules = rules;
    for (const listener of browseRuleListeners) listener();
  }, [rules]);

  // Featured titles filtered by the hoisted rules, topped up from trending when hiding leaves too few.
  const featuredData = useFeatured().data;
  const active = rulesActive(rules);
  const visibleFeatured = useMemo(() => browseVisible(featuredData, rules), [featuredData, rules]);
  const featuredShort = active && !!visibleFeatured && visibleFeatured.length < FEATURED_MIN;
  const topUpSeries = useCatalog("series", "trending", undefined, featuredShort);
  const topUpMovies = useCatalog("movie", "trending", undefined, featuredShort);
  const items = useMemo(() => {
    if (!featuredShort || !visibleFeatured) return visibleFeatured;
    const have = new Set(visibleFeatured.map((m) => m.id));
    const fit = (list?: MetaPreview[]) =>
      (browseVisible(list, rules) ?? []).filter((m) => m.background && m.description && !have.has(m.id));
    const s = fit(topUpSeries.data);
    const m = fit(topUpMovies.data);
    const extra: MetaPreview[] = [];
    for (let i = 0; i < Math.max(s.length, m.length); i++) {
      if (s[i]) extra.push(s[i]);
      if (m[i]) extra.push(m[i]);
    }
    return [...visibleFeatured, ...extra].slice(0, FEATURED_MAX);
  }, [featuredShort, visibleFeatured, topUpSeries.data, topUpMovies.data, rules]);

  const t = useT();
  const seeds = useSeeds();
  const taste = useTasteProfile();
  const shelves = useMemo(() => todaysShelves(seeds, taste, t), [seeds, taste, t]);
  const shownAbove = useShownAbove(shelves, items ?? NO_TITLES);
  const watched = useWatchedIds();

  // Recommendations also skip what you're watching or have watched; preserve per-shelf Set identity
  // when neither shownAbove[i] nor watched changed, so loading other shelves never busts "because" memos.
  const becauseCache = useRef<Map<string, { above: Set<string>; watched: Set<string>; merged: Set<string> }>>(new Map());
  const excludes = useMemo(() => {
    const cache = becauseCache.current;
    const nextCache = new Map<string, { above: Set<string>; watched: Set<string>; merged: Set<string> }>();
    const out = shelves.map((shelf, i) => {
      const above = shownAbove[i];
      if (shelf.kind !== "because") return above;
      const key = `${shelf.type}:${shelf.seed}`;
      const hit = cache.get(key);
      if (hit && hit.above === above && hit.watched === watched) {
        nextCache.set(key, hit);
        return hit.merged;
      }
      const merged = new Set<string>(above);
      for (const id of watched) merged.add(id);
      nextCache.set(key, { above, watched, merged });
      return merged;
    });
    becauseCache.current = nextCache;
    return out;
  }, [shelves, shownAbove, watched]);
  const { data: settings } = useSettings();
  const addonRows = useHomeCatalogs();
  const qc = useQueryClient();
  const { navigate } = useNavigation();

  const surpriseMe = useCallback(() => {
    const pool: MetaPreview[] = [...(items ?? [])];
    for (const s of shelves) {
      const list = qc.getQueryData<MetaPreview[]>(shelfKey(s));
      if (list?.length) pool.push(...list);
    }
    const chosen = pickForMe(pool, watched, taste);
    if (chosen) navigate({ name: "detail", type: chosen.type, id: chosen.id, preview: chosen });
  }, [items, shelves, qc, watched, taste, navigate]);

  return { items, shelves, excludes, watched, settings, addonRows, surpriseMe, rules };
}

export function useShelfItems(shelf: HomeShelf, enabled: boolean, exclude: Set<string>, rulesOverride?: BrowseRules) {
  const sharedRules = useSyncExternalStore(subscribeSharedRules, getSharedRules, () => NO_RULES);
  const rules = rulesOverride ?? sharedRules;
  const viewing = useViewingLimit();
  const isCatalog = shelf.kind === "catalog";
  const catalog = useCatalog(shelf.type, isCatalog ? shelf.id : "", isCatalog ? shelf.genre : undefined, enabled && isCatalog);
  const recommended = useRecommend(shelf.type, isCatalog ? "" : shelf.seed, enabled && !isCatalog);
  const { data, isLoading, isError } = isCatalog ? catalog : recommended;
  // Nothing to play and nothing to show (#337) stays out.
  // Hidden and watched titles go too, using the single hoisted BrowseRules subscription.
  const listable = useListable(data);
  const visible = useMemo(() => browseVisible(listable, rules), [listable, rules]);
  const skipCount = listable?.length ?? 0;
  const short = isCatalog && enabled && skipCount > 0 && rulesActive(rules) && (visible?.length ?? 0) < TOP_UP_BELOW;
  const { data: next } = useQuery({
    queryKey: [...keys.catalog(shelf.type, isCatalog ? shelf.id : "", isCatalog ? shelf.genre : undefined), "more", skipCount],
    queryFn: () => api.catalog(shelf.type, (shelf as Extract<HomeShelf, { kind: "catalog" }>).id, skipCount, (shelf as Extract<HomeShelf, { kind: "catalog" }>).genre, catalogBound(shelf.type)),
    enabled: short,
  });
  const shown = useMemo(() => {
    if (!short || !next?.length || !visible || !listable) return visible;
    const seen = new Set(listable.map((m) => m.id));
    const bounded = keepWithinLimit(
      next.filter((m) => !seen.has(m.id)),
      viewing,
    );
    return [...visible, ...(browseVisible(bounded, rules) ?? [])];
  }, [short, next, visible, listable, rules, viewing]);
  const items = useMemo(() => {
    const fresh = (shown ?? []).filter((m) => !exclude.has(m.id));
    return fresh.length >= MIN_FRESH || shelf.kind === "because" ? fresh : (shown ?? []);
  }, [shown, exclude, shelf.kind]);
  const skip = isError || (shelf.kind === "because" && !!data && items.length < 4);
  return { items: isLoading || !enabled ? undefined : items, skip };
}
