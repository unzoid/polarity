import { storeLocal } from "../errors";
import { isRecord, storedJson } from "../parse";
import { isMediaList, spaceKey, type MediaList, type Space, type StorageSlice, type TokenCaller } from "./http";

export type { StorageSlice };
export type FlushResult = "done" | "empty" | "signed-out" | "offline";

export const readQueue = <Op>(storage: Pick<Storage, "getItem">, key: string, readOp: (v: unknown) => Op | undefined): Op[] => {
  const v = storedJson(storage, key);
  return Array.isArray(v) ? v.map(readOp).filter((op): op is Op => !!op) : [];
};
export const writeQueue = <Op>(storage: StorageSlice, key: string, ops: Op[], maxOps: number) =>
  ops.length ? storeLocal(key, JSON.stringify(ops.slice(-maxOps)), storage) : storage.removeItem(key);

export function readMediaOp<Ref>(
  v: unknown, readRef: (v: unknown) => Ref | undefined,
  readExtra: (list: MediaList, extra: Record<string, unknown>, remove: boolean) => Record<string, string | number | undefined> | null | undefined,
): { list: MediaList; remove?: true; ref: Ref; extra?: Record<string, string | number> } | undefined {
  if (!isRecord(v) || !isMediaList(v.list)) return undefined;
  const ref = readRef(v.ref);
  if (!ref) return undefined;
  const remove = v.remove === true, raw = readExtra(v.list, isRecord(v.extra) ? v.extra : {}, remove);
  if (raw === null) return undefined;
  const extra = raw ? Object.fromEntries(Object.entries(raw).filter(([, x]) => x !== undefined)) as Record<string, string | number> : undefined;
  return { list: v.list, ref, ...(remove ? { remove: true as const } : {}), ...(extra && Object.keys(extra).length ? { extra } : {}) };
}

export async function flushSyncQueue<Op, Link extends { token: string; refused?: boolean }>(opts: {
  storage: StorageSlice; key: string; maxOps: number; readOp: (v: unknown) => Op | undefined;
  liveLink: (renew: boolean) => Promise<Link | undefined>; saveLink: (link: Link) => Promise<void>;
  getLink?: () => Promise<Link | undefined>; onLinkRefused?: () => void;
  nextBatch: (ops: Op[]) => Op[]; sendBatch: (batch: Op[], link: Link) => Promise<void>;
  isSignedOut: (e: unknown) => boolean; isOffline: (e: unknown) => boolean; onRefused: (e: unknown, batch: Op[]) => void;
}): Promise<FlushResult> {
  let ops = readQueue(opts.storage, opts.key, opts.readOp);
  if (!ops.length) return "empty";
  let link = await opts.liveLink(false).catch(() => null);
  if (link === null) return "offline";
  if (!link) return "signed-out";
  for (let renewed = false; ops.length;) {
    const batch = opts.nextBatch(ops);
    try { await opts.sendBatch(batch, link); } catch (e) {
      if (opts.isSignedOut(e)) {
        const fresh = renewed ? undefined : await opts.liveLink(true).catch(() => null);
        if (fresh === null) return "offline";
        renewed = true;
        if (fresh) { link = fresh; continue; }
        const cur = opts.getLink ? await opts.getLink().catch(() => undefined) : link;
        if (cur && cur.token === link.token) {
          await opts.saveLink({ ...cur, refused: true });
          opts.onLinkRefused?.();
        }
        return "signed-out";
      }
      if (opts.isOffline(e)) return "offline";
      opts.onRefused(e, batch);
    }
    const sent = batch.map((o) => JSON.stringify(o));
    ops = readQueue(opts.storage, opts.key, opts.readOp).filter((o) => { const i = sent.indexOf(JSON.stringify(o)); return i < 0 ? true : (sent.splice(i, 1), false); });
    writeQueue(opts.storage, opts.key, ops, opts.maxOps);
  }
  return "done";
}

export interface ListQueueDeps<Link, Caller = TokenCaller> {
  storage: StorageSlice; liveLink: (space: Space, renew: boolean) => Promise<Link | undefined>;
  saveLink: (space: Space, link: Link) => Promise<void>; send: (path: string, body: unknown, caller: Caller) => Promise<unknown>;
  getLink?: (space: Space) => Promise<Link | undefined>; onLinkRefused?: () => void;
}

export function createListSyncQueue<
  List extends string, Ref, Op extends { list: List; remove?: true; ref: Ref; extra?: Record<string, string | number> },
  Link extends { token: string; refused?: boolean }, Deps extends ListQueueDeps<Link>,
>(cfg: {
  service: string; readOp: (v: unknown) => Op | undefined; sameRef: (a: Ref, b: Ref) => boolean;
  pathOf: (list: List, remove: boolean) => string; bodyOf: (batch: Op[], remove: boolean) => unknown;
  isSignedOut: (e: unknown) => boolean; isOffline: (e: unknown) => boolean; onRefused: (e: unknown, batch: Op[], deps: Deps) => void;
  liveLink: Deps["liveLink"]; saveLink: Deps["saveLink"]; send: Deps["send"];
  getLink?: Deps["getLink"]; onLinkRefused?: Deps["onLinkRefused"]; extraDeps?: () => Partial<Deps>;
}) {
  const key = spaceKey(`polar.${cfg.service}.queue`);
  const pending = (space: Space, storage: Pick<Storage, "getItem"> = localStorage): Op[] => readQueue(storage, key(space), cfg.readOp);
  const defaults = (): Deps => ({
    storage: localStorage, liveLink: cfg.liveLink, saveLink: cfg.saveLink, send: cfg.send,
    ...(cfg.getLink ? { getLink: cfg.getLink } : {}),
    ...(cfg.onLinkRefused ? { onLinkRefused: cfg.onLinkRefused } : {}),
    ...cfg.extraDeps?.(),
  }) as Deps;
  return {
    key, pending,
    enqueue: (space: Space, add: Op[], storage: StorageSlice = localStorage) => {
      if (!add.length) return;
      let ops = pending(space, storage);
      for (const op of add) ops = [...ops.filter((o) => !(o.list === op.list && cfg.sameRef(o.ref, op.ref))), op];
      writeQueue(storage, key(space), ops, 500);
    },
    clear: (space: Space, storage: Pick<Storage, "removeItem"> = localStorage) => storage.removeItem(key(space)),
    flush: (space: Space, deps: Deps = defaults()) => flushSyncQueue<Op, Link>({
      storage: deps.storage, key: key(space), maxOps: 500, readOp: cfg.readOp,
      liveLink: (renew) => deps.liveLink(space, renew), saveLink: (link) => deps.saveLink(space, link),
      getLink: deps.getLink ? () => deps.getLink!(space) : undefined, onLinkRefused: deps.onLinkRefused,
      nextBatch: (ops) => { let n = 1; while (n < ops.length && n < 100 && ops[n].list === ops[0].list && !!ops[n].remove === !!ops[0].remove) n++; return ops.slice(0, n); },
      sendBatch: async (batch, link) => void (await deps.send(cfg.pathOf(batch[0].list, !!batch[0].remove), cfg.bodyOf(batch, !!batch[0].remove), { token: link.token })),
      isSignedOut: cfg.isSignedOut, isOffline: cfg.isOffline, onRefused: (e, batch) => cfg.onRefused(e, batch, deps),
    }),
  };
}
