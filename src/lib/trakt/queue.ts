import { isRecord, num, str } from "../parse";
import { createListeners } from "../store";
import { createListSyncQueue, readMediaOp, type FlushResult, type ListQueueDeps } from "../syncCore/queue";
import { IMDB_RE, sameMediaRef, type MediaList } from "../syncCore/sync";
import { trakt, TraktError, traktOffline, TraktSignedOut, type TraktCaller } from "./api";
import { syncBody, type TraktRef } from "./items";
import { getTraktLink, liveTraktLink, saveTraktLink, traktLinkChanged, type TraktLink } from "./linking";

export type TraktList = MediaList;
export type TraktFlushResult = FlushResult;
export interface TraktOp { list: TraktList; remove?: true; ref: TraktRef; extra?: Record<string, string | number> }
export interface TraktQueueDeps extends ListQueueDeps<TraktLink, TraktCaller> { full: (list: TraktList) => void }

const fullListeners = createListeners<[TraktList]>();
export const onTraktFull = fullListeners.subscribe;

function readRef(v: unknown): TraktRef | undefined {
  if (!isRecord(v)) return undefined;
  const imdb = str(v.imdb);
  if (!imdb || !IMDB_RE.test(imdb)) return undefined;
  if (v.kind === "movie" || v.kind === "show") return { kind: v.kind, imdb };
  const [season, number] = [num(v.season), num(v.number)];
  return v.kind === "episode" && season !== undefined && number !== undefined ? { kind: "episode", imdb, season, number } : undefined;
}

export const readTraktOp = (v: unknown): TraktOp | undefined =>
  readMediaOp(v, readRef, (_list, raw) => {
    const extra: Record<string, string | number> = {};
    for (const [k, x] of Object.entries(raw)) if (((k === "watched_at" || k === "rated_at") && typeof x === "string") || (k === "rating" && typeof x === "number")) extra[k] = x;
    return extra;
  });

export const { key: traktQueueKey, pending: pendingTraktOps, enqueue: enqueueTrakt, clear: clearTraktQueue, flush: flushTrakt } =
  createListSyncQueue<TraktList, TraktRef, TraktOp, TraktLink, TraktQueueDeps>({
    service: "trakt", readOp: readTraktOp, sameRef: (a, b) => sameMediaRef(a, b, (x, y) => x.imdb === y.imdb),
    pathOf: (list, remove) => `/sync/${list}${remove ? "/remove" : ""}`,
    bodyOf: (batch, remove) => syncBody(batch.map((o) => ({ ref: o.ref, extra: remove ? undefined : o.extra }))),
    isSignedOut: (e) => e instanceof TraktSignedOut, isOffline: traktOffline,
    onRefused: (e, batch, deps) => (e instanceof TraktError && e.status === 420 ? deps.full(batch[0].list) : console.warn("Trakt: a change was refused and dropped")),
    liveLink: liveTraktLink, saveLink: saveTraktLink, getLink: getTraktLink, onLinkRefused: traktLinkChanged, send: (path, body, caller) => trakt("POST", path, body, caller),
    extraDeps: () => ({ full: fullListeners.emit }),
  });
