import { useMemo, useSyncExternalStore } from "react";
import { createMediaSyncCoordinator, importLibraryChanges, runScrobble, WATCHED_THRESHOLD, type MediaSyncDeps, type ScrobbleAction, type ScrobbleDeps as CoreScrobbleDeps, type ScrobbleOutcome } from "../syncCore/sync";
import type { ContentType } from "../types";
import { trakt, TraktError, TraktSignedOut, type TraktCaller } from "./api";
import { scrobbleBody, traktRefOf, type TraktRef } from "./items";
import { getTraktLink, liveTraktLink, onTraktLinked, saveTraktLink, traktLinkChanged, useTraktLink, type TraktLink } from "./linking";
import { forgetTraktRatings, forgetTraktSeen, keepTraktRating, onTraktRatings, pullTrakt, realPullDeps, traktRatings, type PullResult } from "./pull";
import { clearTraktQueue, enqueueTrakt, flushTrakt, pendingTraktOps, type TraktFlushResult, type TraktOp } from "./queue";

export type { ScrobbleAction };
export const TRAKT_WATCHED = WATCHED_THRESHOLD;
export type ScrobbleDeps = CoreScrobbleDeps<TraktLink, TraktCaller>;
export type TraktSyncDeps = MediaSyncDeps<TraktLink, PullResult, TraktFlushResult>;
export interface WatchedVideo { videoId: string; type: ContentType }

export function scrobble(action: ScrobbleAction, ref: TraktRef, progress: number, deps: ScrobbleDeps): Promise<ScrobbleOutcome> {
  const outcome = (p: number): ScrobbleOutcome => (action === "stop" && p >= TRAKT_WATCHED ? "watched" : "sent");
  return runScrobble({
    ...deps, action, body: scrobbleBody(ref), progress, isSignedOut: (e) => e instanceof TraktSignedOut,
    onAnswer: (_a, p) => outcome(p), onError: (e, p) => (e instanceof TraktError && e.status === 409 ? outcome(p) : "none"),
  });
}
export const sendScrobble = (path: string, body: unknown, caller: TraktCaller) => trakt("POST", path, body, caller);

const coord = createMediaSyncCoordinator<TraktLink, TraktRef, TraktOp, PullResult, TraktFlushResult>({
  name: "Trakt", lookEvery: 5 * 60_000, getLink: getTraktLink, liveLink: (space) => liveTraktLink(space),
  flush: (space) => flushTrakt(space), pull: (space, link, isActive) => pullTrakt(space, link, realPullDeps(importLibraryChanges, isActive)),
  refOf: traktRefOf, ratingId: (_item, ref) => ref.imdb, keepRating: keepTraktRating,
  pendingCount: (space, storage) => pendingTraktOps(space, storage).length,
  enqueue: enqueueTrakt, saveLink: saveTraktLink, notifyLinkChanged: traktLinkChanged, onLinked: onTraktLinked,
  onUnlink: (of, storage) => (clearTraktQueue(of, storage), forgetTraktSeen(of, storage), forgetTraktRatings(of, storage)),
  onLibrary: (item, inLibrary) => noteTraktLibrary(item, inLibrary),
});
export const { setDeps: setTraktSyncDeps, setSpace: setTraktSpace, pause: pauseTrakt, space: traktSpace, sync: syncTrakt, noteWatched: noteTraktWatched, rate: rateTrakt, setWatchlist: setTraktWatchlist } = coord;

export async function noteTraktLibrary(item: { id: string; type: ContentType }, inLibrary: boolean): Promise<void> {
  if (coord.paused()) return;
  const ref = traktRefOf(item.id, item.type), of = coord.space();
  if (!ref || !(await coord.use().getLink(of))?.watchlist || coord.paused() || coord.space() !== of) return;
  await coord.queue([inLibrary ? { list: "watchlist", ref } : { list: "watchlist", remove: true, ref }]);
}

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
export const useTraktNotSent = (id: string | undefined): boolean => useTraktLink().state === "linked" && !!id?.startsWith("kitsu:");
