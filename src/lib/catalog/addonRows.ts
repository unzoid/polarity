import { useQueries, useQuery } from "@tanstack/react-query";
import { useCallback, useMemo } from "react";
import { api } from "../api";
import { keys, useAddons } from "../net/queries";
import { setPrefs, usePref } from "../settings/prefs";
import type { MetaPreview } from "../types";
import { keepWithinLimit, useViewingLimit } from "./viewingLimit";
import {
  type AddonCatalog, type HomeCatalogs,
  addonCatalogs, catalogExtra, homeCatalogs, readHomeCatalogs, searchable, writeHomeCatalogs,
} from "./addonCatalogs";

export function useAddonCatalogs(): AddonCatalog[] {
  const { data: addons } = useAddons();
  return useMemo(() => addonCatalogs((addons ?? []).filter((a) => !a.disabled)), [addons]);
}

export function useHomeCatalogSetting(): [HomeCatalogs, (next: HomeCatalogs) => void] {
  const addonCatalogsHome = usePref("addonCatalogsHome");
  const setting = useMemo(() => readHomeCatalogs(addonCatalogsHome), [addonCatalogsHome]);
  const set = useCallback((next: HomeCatalogs) => setPrefs({ addonCatalogsHome: writeHomeCatalogs(next) }), []);
  return [setting, set];
}

export function useHomeCatalogs(): AddonCatalog[] {
  const catalogs = useAddonCatalogs();
  const [setting] = useHomeCatalogSetting();
  return useMemo(() => homeCatalogs(catalogs, setting), [catalogs, setting]);
}

export function catalogItems(c: AddonCatalog, list: readonly MetaPreview[]): MetaPreview[] {
  const seen = new Set<string>();
  return list.filter((m) => m.type === c.type && !seen.has(m.id) && seen.add(m.id));
}

export const useAddonCatalogRow = (c: AddonCatalog, enabled = true) => {
  const viewing = useViewingLimit();
  return useQuery({
    queryKey: keys.addonCatalog(c.addon, c.type, c.id),
    queryFn: async () => catalogItems(c, await api.addonCatalog(c.addon, c.type, c.id, catalogExtra(c, {}))),
    enabled, staleTime: 30 * 60_000, retry: false,
    select: useCallback((list: MetaPreview[]) => keepWithinLimit(list, viewing), [viewing]),
  });
};

const MAX_SEARCHED = 12;

export function useAddonSearches(query: string): { catalog: AddonCatalog; items?: MetaPreview[]; failed: boolean }[] {
  const catalogs = useAddonCatalogs().filter(searchable).slice(0, MAX_SEARCHED);
  const results = useQueries({
    queries: catalogs.map((c) => ({
      queryKey: keys.addonSearch(c.addon, c.type, c.id, query),
      queryFn: async () => catalogItems(c, await api.addonCatalog(c.addon, c.type, c.id, catalogExtra(c, { search: query }))),
      enabled: !!query, staleTime: 5 * 60_000, retry: false,
    })),
  });
  return catalogs.map((catalog, i) => ({ catalog, items: results[i].data, failed: results[i].isError }));
}
