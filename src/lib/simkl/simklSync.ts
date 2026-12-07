import { isRecord, str } from "../parse";
import { createMediaSyncCoordinator, importLibraryChanges, runScrobble, WATCHED_THRESHOLD, type MediaSyncDeps, type ScrobbleAction, type ScrobbleDeps, type ScrobbleOutcome } from "../syncCore/sync";
import type { ContentType } from "../types";
import { simkl, SimklError, SimklSignedOut, type SimklCaller } from "./api";
import { simklKindOf, simklRefOf, simklScrobbleBody, type SimklRef, type SimklStatus } from "./items";
import { getSimklLink, liveSimklLink, onSimklLinked, saveSimklLink, simklLinkChanged, type SimklLink } from "./linking";
import { forgetSimklSeen, keepSimklRating, noteSimklItem, pullSimkl, realSimklPullDeps, simklItems, simklRatings, type SimklPullResult } from "./pull";
import { clearSimklQueue, enqueueSimkl, flushSimkl, pendingSimklOps, type SimklFlushResult, type SimklOp } from "./queue";

export type SimklSyncDeps = MediaSyncDeps<SimklLink, SimklPullResult, SimklFlushResult>;
export interface SimklWatchedVideo { videoId: string; type: ContentType }
export type SimklScrobbleAction = ScrobbleAction;
export const SIMKL_WATCHED = WATCHED_THRESHOLD;
export type SimklScrobbleDeps = ScrobbleDeps<SimklLink, SimklCaller>;

export const scrobbleSimkl = (action: SimklScrobbleAction, ref: SimklRef, progress: number, deps: SimklScrobbleDeps): Promise<ScrobbleOutcome> =>
  runScrobble({
    ...deps, action, body: simklScrobbleBody(ref), progress, isSignedOut: (e) => e instanceof SimklSignedOut,
    onAnswer: (answer, p) => {
      if (action !== "stop") return "sent";
      const made = isRecord(answer) ? str(answer.action) : undefined;
      return made === "scrobble" || (made === undefined && p >= SIMKL_WATCHED) ? "watched" : "sent";
    },
    onError: (e) => (action === "stop" && e instanceof SimklError && e.status === 409 ? "watched" : "none"),
  });
export const sendSimklScrobble = (path: string, body: unknown, caller: SimklCaller) => simkl("POST", path, body, caller);

const coord = createMediaSyncCoordinator<SimklLink, SimklRef, SimklOp, SimklPullResult, SimklFlushResult>({
  name: "Simkl", lookEvery: 15 * 60_000, getLink: getSimklLink, liveLink: (space) => liveSimklLink(space),
  flush: (space) => flushSimkl(space), pull: (space, link, isActive) => pullSimkl(space, link, realSimklPullDeps(importLibraryChanges, isActive)),
  refOf: simklRefOf, ratingId: (item) => item.id, keepRating: keepSimklRating,
  pendingCount: (space, storage) => pendingSimklOps(space, storage).length,
  enqueue: enqueueSimkl, saveLink: saveSimklLink, notifyLinkChanged: simklLinkChanged, onLinked: onSimklLinked,
  onUnlink: (of, storage) => (clearSimklQueue(of, storage), forgetSimklSeen(of, storage)),
  onLibrary: (item, inLibrary) => noteSimklLibrary(item, inLibrary),
});
export const { setDeps: setSimklSyncDeps, setSpace: setSimklSpace, pause: pauseSimkl, space: simklSpace, sync: syncSimkl, noteWatched: noteSimklWatched, rate: rateSimkl, setWatchlist: setSimklWatchlist } = coord;

const titleRef = (item: { id: string; type: ContentType }) => { const r = simklRefOf(item.id, item.type); return r && r.kind !== "episode" ? r : undefined; };

export async function noteSimklLibrary(item: { id: string; type: ContentType }, inLibrary: boolean): Promise<void> {
  if (coord.paused()) return;
  const ref = titleRef(item), d = coord.use(), of = coord.space();
  const link = await d.getLink(of);
  if (!ref || !coord.usable(link) || !link.watchlist || coord.paused() || coord.space() !== of) return;
  const listed = simklItems(of, d.storage)[item.id];
  if (inLibrary && !listed) {
    noteSimklItem(of, item.id, { kind: simklKindOf(ref), status: "plantowatch" }, d.storage);
    await coord.queue([{ list: "watchlist", ref, extra: { to: "plantowatch" } }]);
  } else if (!inLibrary && listed?.status === "plantowatch") {
    noteSimklItem(of, item.id, null, d.storage);
    await coord.queue([{ list: "watchlist", remove: true, ref }]);
  }
}

export async function setSimklStatus(item: { id: string; type: ContentType }, status: SimklStatus | null): Promise<void> {
  if (coord.paused()) return;
  const ref = titleRef(item), d = coord.use(), of = coord.space();
  if (!ref || !coord.usable(await d.getLink(of)) || coord.paused() || coord.space() !== of) return;
  if (status) {
    noteSimklItem(of, item.id, { kind: simklKindOf(ref), status }, d.storage);
    return coord.queue([{ list: "watchlist", ref, extra: { to: status } }]);
  }
  const rated = simklRatings(of, d.storage)?.[item.id] !== undefined;
  noteSimklItem(of, item.id, null, d.storage);
  if (rated) keepSimklRating(of, item.id, null, d.storage);
  await coord.queue([{ list: "watchlist", remove: true, ref }, ...(rated ? [{ list: "ratings" as const, remove: true as const, ref }] : [])]);
}
