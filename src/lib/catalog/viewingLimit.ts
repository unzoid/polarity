import { useMemo } from "react";
import { t, type TranslateFn } from "../i18n";
import { getPrefs, usePref, type Prefs } from "../settings/prefs";
import { queryClient } from "../net/queryClient";
import { keys } from "../net/queryKeys";
import type { ContentType, Settings } from "../types";
import { allowed, discoverBound, regionOf } from "./ageRating";
import { getActiveLock, onActiveLock, useActiveLock } from "../account/unlock";
import type { ProfileLock } from "../account/profileLock";

export interface ViewingLimit { limit: number | null; hideUnrated: boolean }
export const LIMIT_NOTICE = "Not shown at this profile's limit";
export const limitNotice = (translate: TranslateFn = t) => translate("browse.viewingLimitNotice");

export const limitOf = (p: Pick<Prefs, "viewingLimit" | "viewingHideUnrated">, lock: ProfileLock | null = null): ViewingLimit => {
  if (lock?.viewingLimit != null) return { limit: lock.viewingLimit, hideUnrated: lock.hideUnrated };
  const limit = p.viewingLimit > 0 ? p.viewingLimit : null;
  return { limit, hideUnrated: limit !== null && p.viewingHideUnrated };
};

export function useViewingLimit(): ViewingLimit {
  const viewingLimit = usePref("viewingLimit");
  const viewingHideUnrated = usePref("viewingHideUnrated");
  const lock = useActiveLock();
  return useMemo(() => limitOf({ viewingLimit, viewingHideUnrated }, lock), [viewingLimit, viewingHideUnrated, lock]);
}

export const getViewingLimit = (): ViewingLimit => limitOf(getPrefs(), getActiveLock());
export const useLimitFromProfile = () => useActiveLock()?.viewingLimit != null;

let lastLimit = getActiveLock()?.viewingLimit ?? null;
onActiveLock(() => {
  const limit = getActiveLock()?.viewingLimit ?? null;
  if (limit === lastLimit) return;
  lastLimit = limit;
  for (const queryKey of [["catalog"], ["discover"], ["featured"]]) void queryClient.invalidateQueries({ queryKey });
});

export const withinLimit = (item: { certification?: string } | undefined, v: ViewingLimit) => allowed(item?.certification, v.limit, v.hideUnrated);
export const keepWithinLimit = <T extends { certification?: string }>(items: T[], v: ViewingLimit): T[] =>
  v.limit === null ? items : items.filter((m) => withinLimit(m, v));

export function useTitleVerdict(item: { certification?: string } | undefined, settled: boolean): "show" | "hide" | "wait" {
  const viewing = useViewingLimit();
  if (viewing.limit === null) return "show";
  return !settled ? "wait" : withinLimit(item, viewing) ? "show" : "hide";
}

export function useMatureContent(): Prefs["matureContent"] {
  const matureContent = usePref("matureContent");
  return useViewingLimit().limit === null ? matureContent : "hide";
}

export function catalogBound(type: ContentType): { certCountry: string; certMax: string } | undefined {
  if (type !== "movie") return undefined;
  const bound = discoverBound(getViewingLimit().limit, regionOf(queryClient.getQueryData<Settings>(keys.settings)?.language));
  return bound ? { certCountry: bound.country, certMax: bound.max } : undefined;
}
