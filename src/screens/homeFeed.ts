import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useMemo } from "react";
import {
  pickForMe, shelfKey, todaysShelves, useBrowseFeatured, useBrowseShelf, useFeatured,
  useHomeCatalogs, useListable, useSeeds, useShownAbove, useTasteProfile, type Shelf as HomeShelf,
} from "../lib/catalog";
import { useCatalog, useContinueWatching, useRecommend, useSettings, useWatchHistory } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { MetaPreview } from "../lib/types";

const NO_TITLES: MetaPreview[] = [];
const MIN_FRESH = 6;

export function useWatchedIds() {
  const { data: watching } = useContinueWatching();
  const { data: history } = useWatchHistory();
  return useMemo(
    () => new Set([...(watching ?? []).map((p) => p.metaId), ...(history ?? []).map((p) => p.metaId)]),
    [watching, history],
  );
}

export function useHomeFeed() {
  const items = useBrowseFeatured(useFeatured().data);
  const seeds = useSeeds();
  const taste = useTasteProfile();
  const shelves = useMemo(() => todaysShelves(seeds, taste), [seeds, taste]);
  const shownAbove = useShownAbove(shelves, items ?? NO_TITLES);
  const watched = useWatchedIds();
  const excludes = useMemo(
    () => shelves.map((shelf, i) => (shelf.kind === "because" ? new Set([...shownAbove[i], ...watched]) : shownAbove[i])),
    [shelves, shownAbove, watched],
  );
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

  return { items, shelves, excludes, watched, settings, addonRows, surpriseMe };
}

export function useShelfItems(shelf: HomeShelf, enabled: boolean, exclude: Set<string>) {
  const isCatalog = shelf.kind === "catalog";
  const catalog = useCatalog(shelf.type, isCatalog ? shelf.id : "", isCatalog ? shelf.genre : undefined, enabled && isCatalog);
  const recommended = useRecommend(shelf.type, isCatalog ? "" : shelf.seed, enabled && !isCatalog);
  const { data, isLoading, isError } = isCatalog ? catalog : recommended;
  const shown = useBrowseShelf(useListable(data), isCatalog ? { type: shelf.type, id: shelf.id, genre: shelf.genre } : undefined);
  const items = useMemo(() => {
    const fresh = (shown ?? []).filter((m) => !exclude.has(m.id));
    return fresh.length >= MIN_FRESH || shelf.kind === "because" ? fresh : (shown ?? []);
  }, [shown, exclude, shelf.kind]);
  const skip = isError || (shelf.kind === "because" && !!data && items.length < 4);
  return { items: isLoading || !enabled ? undefined : items, skip };
}
