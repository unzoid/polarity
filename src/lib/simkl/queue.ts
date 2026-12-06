import { isRecord, num, str } from "../parse";
import { createListSyncQueue, readMediaOp, type FlushResult, type ListQueueDeps } from "../syncCore/queue";
import { IMDB_RE, positiveInt, validRating10, type MediaList } from "../syncCore/sync";
import { simkl, SimklError, simklOffline, SimklSignedOut, type SimklCaller } from "./api";
import { sameSimklRef, SIMKL_STATUSES as STATUSES, simklSyncBody, type SimklIds, type SimklRef, type SimklStatus } from "./items";
import { getSimklLink, liveSimklLink, saveSimklLink, simklLinkChanged, type SimklLink } from "./linking";

export type SimklListName = MediaList;
export type SimklFlushResult = FlushResult;
export interface SimklOp { list: SimklListName; remove?: true; ref: SimklRef; extra?: Record<string, string | number> }
export type SimklQueueDeps = ListQueueDeps<SimklLink, SimklCaller>;

function readRef(v: unknown): SimklRef | undefined {
  if (!isRecord(v) || !isRecord(v.ids)) return undefined;
  const imdb = str(v.ids.imdb), kitsu = typeof v.ids.kitsu === "number" ? positiveInt(v.ids.kitsu) : undefined;
  const ids: SimklIds | undefined = imdb !== undefined ? (IMDB_RE.test(imdb) ? { imdb } : undefined) : kitsu ? { kitsu } : undefined;
  if (!ids) return undefined;
  if (v.kind === "movie" || v.kind === "show") return { kind: v.kind, ids };
  const number = num(v.number), season = num(v.season);
  if (v.kind !== "episode" || number === undefined) return undefined;
  return "kitsu" in ids ? { kind: "episode", ids, number } : season === undefined ? undefined : { kind: "episode", ids, season, number };
}

export const readSimklOp = (v: unknown): SimklOp | undefined =>
  readMediaOp(v, readRef, (list, extra, remove) => {
    if (list === "history") return typeof extra.watched_at === "string" ? { watched_at: extra.watched_at } : undefined;
    if (list === "watchlist") return STATUSES.includes(extra.to as SimklStatus) ? { to: extra.to as SimklStatus } : undefined;
    if (list === "ratings" && !remove) {
      const rating = num(extra.rating);
      return validRating10(rating) ? { rating, rated_at: typeof extra.rated_at === "string" ? extra.rated_at : undefined } : null;
    }
    return undefined;
  });

export const { key: simklQueueKey, pending: pendingSimklOps, enqueue: enqueueSimkl, clear: clearSimklQueue, flush: flushSimkl } =
  createListSyncQueue<SimklListName, SimklRef, SimklOp, SimklLink, SimklQueueDeps>({
    service: "simkl", readOp: readSimklOp, sameRef: sameSimklRef,
    pathOf: (list, remove) => (list === "ratings" ? (remove ? "/sync/ratings/remove" : "/sync/ratings") : remove ? "/sync/history/remove" : list === "history" ? "/sync/history" : "/sync/add-to-list"),
    bodyOf: (batch, remove) => simklSyncBody(batch.map((o) => ({ ref: o.ref, extra: remove ? undefined : o.extra }))),
    isSignedOut: (e) => e instanceof SimklSignedOut, isOffline: simklOffline,
    onRefused: (e) => console.warn("Simkl: a change was refused and dropped", e instanceof SimklError ? e.status : ""),
    liveLink: liveSimklLink, saveLink: saveSimklLink, getLink: getSimklLink, onLinkRefused: simklLinkChanged, send: (path, body, caller) => simkl("POST", path, body, caller),
  });
