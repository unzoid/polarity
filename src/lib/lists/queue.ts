import { isRecord, num } from "../parse";
import { isHttpOffline, type StorageSlice } from "../syncCore/http";
import { flushSyncQueue, readQueue, writeQueue, type FlushResult } from "../syncCore/queue";
import { ListError, SignedOut, type Caller, type EntryChange, type ListEntry, type ListStatus } from "./entry";
import { getLink, listClient, listLinkChanged, liveLink, saveLink, type Link, type ListClient, type ListService } from "./services";

export type { FlushResult };
export type ListOp = { kind: "watched"; mediaId: number; episode: number; total: number | null } | { kind: "set"; mediaId: number; change: EntryChange } | { kind: "remove"; mediaId: number };
export interface QueueDeps {
  storage: StorageSlice; liveLink: (space: string | null, renew: boolean) => Promise<Link | undefined>;
  saveLink: (space: string | null, link: Link) => Promise<void>; client: Pick<ListClient, "entryFor" | "saveEntry" | "deleteEntry" | "name">;
  getLink?: (space: string | null) => Promise<Link | undefined>; onLinkRefused?: () => void;
}

export function afterWatching(entry: ListEntry | null, episode: number, total: number | null | undefined): EntryChange | null {
  if (!Number.isInteger(episode) || episode < 1) return null;
  const last = total != null && total > 0 && episode >= total, progress = total != null && total > 0 ? Math.min(episode, total) : episode;
  if (!entry || entry.status === "PLANNING" || entry.status === "PAUSED" || entry.status === "DROPPED") {
    return last ? { status: "COMPLETED", progress } : { status: "CURRENT", progress: Math.max(progress, entry?.progress ?? 0) };
  }
  if (entry.status === "COMPLETED") return last ? null : { status: "REPEATING", progress };
  if (last) return entry.status === "REPEATING" ? { status: "COMPLETED", progress, repeat: entry.repeat + 1 } : { status: "COMPLETED", progress };
  return progress > entry.progress ? { progress } : null;
}

export const queueKey = (service: ListService, space: string | null) => `polar.lists.queue.${service}.${space ?? "local"}`;
const realDeps = (service: ListService): QueueDeps => ({
  storage: localStorage, liveLink: (space, renew) => liveLink(service, space, renew),
  saveLink: (space, link) => saveLink(service, space, link), getLink: (space) => getLink(service, space),
  onLinkRefused: listLinkChanged, client: listClient(service),
});

export function readOp(v: unknown): ListOp | undefined {
  if (!isRecord(v)) return undefined;
  const mediaId = num(v.mediaId);
  if (mediaId === undefined || mediaId <= 0) return undefined;
  if (v.kind === "watched") { const ep = num(v.episode); return ep === undefined ? undefined : { kind: "watched", mediaId, episode: ep, total: num(v.total) ?? null }; }
  if (v.kind === "remove") return { kind: "remove", mediaId };
  if (v.kind === "set" && isRecord(v.change)) {
    const c = v.change, change: EntryChange = { ...(typeof c.status === "string" ? { status: c.status as ListStatus } : {}) };
    for (const k of ["progress", "score", "repeat"] as const) if (num(c[k]) !== undefined) change[k] = num(c[k]);
    return { kind: "set", mediaId, change };
  }
  return undefined;
}

export const pendingOps = (service: ListService, space: string | null, storage: Pick<Storage, "getItem"> = localStorage): ListOp[] => readQueue(storage, queueKey(service, space), readOp);
export const clearQueue = (service: ListService, space: string | null, storage: Pick<Storage, "removeItem"> = localStorage) => storage.removeItem(queueKey(service, space));

export function enqueue(service: ListService, space: string | null, op: ListOp, storage: StorageSlice = localStorage) {
  const key = queueKey(service, space);
  let ops = readQueue(storage, key, readOp);
  if (op.kind === "remove") ops = ops.filter((o) => o.mediaId !== op.mediaId);
  if (op.kind === "watched") ops = ops.filter((o) => !(o.kind === "watched" && o.mediaId === op.mediaId && o.episode <= op.episode));
  const last = ops.at(-1);
  if (op.kind === "set" && last?.kind === "set" && last.mediaId === op.mediaId) return writeQueue(storage, key, [...ops.slice(0, -1), { ...op, change: { ...last.change, ...op.change } }], 200);
  writeQueue(storage, key, [...ops, op], 200);
}

async function send(op: ListOp, userId: number, caller: Caller, client: QueueDeps["client"]) {
  if (op.kind === "set") return void (await client.saveEntry(op.mediaId, op.change, caller));
  const entry = await client.entryFor(userId, op.mediaId, caller);
  if (op.kind === "remove") return void (entry && (await client.deleteEntry(entry.id, caller)));
  const change = afterWatching(entry, op.episode, op.total);
  if (change) await client.saveEntry(op.mediaId, change, caller);
}

export const flush = (service: ListService, space: string | null, deps: QueueDeps = realDeps(service)): Promise<FlushResult> =>
  flushSyncQueue<ListOp, Link>({
    storage: deps.storage, key: queueKey(service, space), maxOps: 200, readOp,
    liveLink: (renew) => deps.liveLink(space, renew), saveLink: (link) => deps.saveLink(space, link),
    getLink: deps.getLink ? () => deps.getLink!(space) : undefined, onLinkRefused: deps.onLinkRefused,
    nextBatch: (ops) => [ops[0]], sendBatch: ([op], link) => send(op, link.userId, { token: link.token }, deps.client),
    isSignedOut: (e) => e instanceof SignedOut, isOffline: (e) => isHttpOffline(e, ListError),
    onRefused: () => console.warn(`${deps.client.name}: a list change was refused and dropped`),
  });
