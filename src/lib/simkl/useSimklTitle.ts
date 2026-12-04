import { useMemo, useSyncExternalStore } from "react";
import type { ContentType } from "../types";
import { simklAppVersion } from "./api";
import { simklRefOf, type SimklKind, type SimklStatus } from "./items";
import { simklPageUrl } from "./page";
import { onSimklItems, simklItems } from "./pull";
import { onSimklRatings, simklRatings } from "./ratings";
import { rateSimkl, setSimklStatus } from "./simklSync";
import { useSimklLink } from "./useSimklLink";

export interface SimklTitle {
  kind: SimklKind;
  /** The list the title is on, `null` when on none. */
  status: SimklStatus | null;
  /** 1–10, `null` when the profile hasn't rated it. */
  rating: number | null;
  setStatus: (status: SimklStatus | null) => void;
  rate: (rating: number | null) => void;
  /** The title's page on Simkl (page.ts). */
  pageUrl: () => Promise<string | undefined>;
}

/**
 * A title's place on the profile's Simkl lists for its page (#86): `undefined` unless the active
 * profile has a usable Simkl link and Simkl can be told about the title (a `tt…` or `kitsu:N` film
 * or show). What it shows is what the device keeps (pull.ts, ratings.ts); changes go out through
 * the queue.
 */
export function useSimklTitle(item: { id: string; type: ContentType }): SimklTitle | undefined {
  const { space, state } = useSimklLink();
  const ref = simklRefOf(item.id, item.type);
  const active = state === "linked" && !!ref && ref.kind !== "episode";
  const listed = useSyncExternalStore(onSimklItems, () => (active ? simklItems(space)[item.id] : undefined));
  const rating = useSyncExternalStore(onSimklRatings, () => (active ? (simklRatings(space)?.[item.id] ?? null) : null));
  const kind: SimklKind | undefined = !ref || ref.kind === "episode" ? undefined : ref.kind === "movie" ? "movies" : "kitsu" in ref.ids ? "anime" : "shows";
  const itemId = item.id;
  const itemType = item.type;

  return useMemo(() => {
    if (!active || !kind) return undefined;
    const target = { id: itemId, type: itemType };
    return {
      kind,
      status: listed?.status ?? null,
      rating,
      setStatus: (status) => void setSimklStatus(target, status),
      rate: (r) => void rateSimkl(target, r),
      pageUrl: async () => simklPageUrl(target, listed, await simklAppVersion()),
    };
  }, [active, kind, itemId, itemType, listed, rating]);
}
