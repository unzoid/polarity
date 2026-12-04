import { useMemo, useSyncExternalStore } from "react";
import type { ContentType } from "../types";
import { traktRefOf } from "./items";
import { onTraktRatings, traktRatings } from "./ratings";
import { rateTrakt } from "./traktSync";
import { useTraktLink } from "./useTraktLink";

/**
 * A title's Trakt rating for its page (#85): `undefined` unless the active profile has a usable
 * Trakt link and Trakt can be told about the title (a `tt…` film or show). `rating` is 1–10, or
 * `null` when the profile hasn't rated it; `rate` sets it or (with `null`) takes it off.
 */
export function useTraktRating(item: { id: string; type: ContentType }): { rating: number | null; rate: (rating: number | null) => void } | undefined {
  const { space, state } = useTraktLink();
  const ref = traktRefOf(item.id, item.type);
  const imdb = state === "linked" && ref && ref.kind !== "episode" ? ref.imdb : null;
  const rating = useSyncExternalStore(onTraktRatings, () => (imdb ? (traktRatings(space)?.[imdb] ?? null) : null));
  const itemId = item.id;
  const itemType = item.type;
  return useMemo(
    () => (imdb ? { rating, rate: (r) => void rateTrakt({ id: itemId, type: itemType }, r) } : undefined),
    [imdb, rating, itemId, itemType],
  );
}

/**
 * Whether a title's page says it isn't sent to Trakt (#85): the active profile has linked Trakt,
 * and the title is an anime Polarity plays as `kitsu:N`, which has no IMDb page for Trakt to know it by.
 */
export function useTraktNotSent(id: string | undefined): boolean {
  const { state } = useTraktLink();
  return state === "linked" && !!id?.startsWith("kitsu:");
}
