import { storeLocal } from "../errors";
import { nextVideo } from "../library/episodes";
import { storedJson } from "../parse";
import type { ContentType, Meta } from "../types";

export interface RatingService { linked: boolean; known: boolean; rating: number | null }

export interface RatingAskState {
  enabled: boolean; ended: boolean; type: ContentType; lastReleased: boolean;
  nextUp: boolean; follower: boolean; local: boolean; link: boolean;
  shuffle: boolean; dismissed: boolean; services: RatingService[];
}

export function shouldAskRating(s: RatingAskState): boolean {
  if (!s.enabled || !s.ended || s.nextUp || s.follower || s.local || s.link || s.shuffle || s.dismissed) return false;
  if (s.type === "series" && !s.lastReleased) return false;
  const linked = s.services.filter((v) => v.linked);
  return linked.length > 0 && !linked.some((v) => v.rating !== null) && linked.some((v) => v.known);
}

export function lastReleased(meta: Meta | undefined, videoId: string): boolean {
  const current = meta?.videos.find((v) => v.id === videoId);
  return !!meta && !!current && current.season !== 0 && !nextVideo(meta, videoId);
}

const KEY = "polar.ratingDismissed";
const KEEP = 500;
type Store = Pick<Storage, "getItem" | "setItem">;

function dismissedIds(storage: Store): string[] {
  const v = storedJson(storage, KEY);
  return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
}

export const ratingDismissed = (id: string, storage: Store = localStorage): boolean => dismissedIds(storage).includes(id);

export function dismissRating(id: string, storage: Store = localStorage) {
  const ids = [...dismissedIds(storage).filter((x) => x !== id), id];
  storeLocal(KEY, JSON.stringify(ids.slice(-KEEP)), storage);
}
