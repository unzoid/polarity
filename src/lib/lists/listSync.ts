import { playContext, type ListEpisode } from "../anime/playContext";
import { isRecord, num } from "../parse";
import { createLocalStore, createSyncRunner, type StorageSlice } from "../syncCore/sync";
import { readEntry } from "./anilistList";
import type { Caller, ListEntry } from "./entry";
import { enqueue, flush, pendingOps, type FlushResult } from "./queue";
import { getLink, LIST_SERVICES, listClient, liveLink, type Link, type ListService } from "./services";

export interface ListSyncDeps {
  storage: StorageSlice; getLink: (service: ListService, space: string | null) => Promise<Link | undefined>;
  liveLink: (service: ListService, space: string | null) => Promise<Link | undefined>; listEpisode: (videoId: string) => ListEpisode | undefined;
  flush: (service: ListService, space: string | null) => Promise<FlushResult>; changedSince: (service: ListService, userId: number, since: number, caller: Caller) => Promise<ListEntry[]>;
}

let deps: ListSyncDeps | undefined;
const use = () => (deps ??= {
  storage: localStorage, getLink, liveLink: (service, space) => liveLink(service, space),
  listEpisode: (videoId) => playContext.listEpisode(videoId), flush: (service, space) => flush(service, space),
  changedSince: (service, ...args) => listClient(service).changedSince(...args),
});

const seenStore = createLocalStore(
  (service: ListService, space: string | null) => `polar.lists.entries.${service}.${space ?? "local"}`,
  (v: unknown): { at: number; entries: Record<string, ListEntry> } => {
    if (!isRecord(v)) return { at: 0, entries: {} };
    const entries: Record<string, ListEntry> = {};
    for (const e of Object.values(isRecord(v.entries) ? v.entries : {})) { const entry = readEntry(e); if (entry) entries[entry.mediaId] = entry; }
    return { at: num(v.at) ?? 0, entries };
  },
);
export const { key: entriesKey, onChange: onListEntries } = seenStore;

const runner = createSyncRunner(async (_of, looking) => {
  for (const service of LIST_SERVICES) {
    await round(service, runner.space(), looking).catch((e) => console.warn(`${listClient(service).name}: the list could not be brought up to date`, e instanceof Error ? e.name : ""));
  }
}, { onSpaceChange: seenStore.emit, initialDelayMs: 2000 });

export const setListSyncDeps = (d: ListSyncDeps | undefined) => ((deps = d), runner.reset());
export const { setSpace: setListSpace, space: listSpace, sync: syncList } = runner;
export const seenEntry = (service: ListService, mediaId: number, of: string | null = runner.space()) => seenStore.get(use().storage, service, of).entries[mediaId];
export const forgetListEntries = (service: ListService, of: string | null) => seenStore.forget(use().storage, service, of);

export function keepEntry(service: ListService, of: string | null, entry: ListEntry | null, mediaId = entry?.mediaId) {
  if (mediaId === undefined) return;
  const d = use(), prev = seenStore.get(d.storage, service, of);
  const entries = { ...prev.entries };
  if (entry) entries[mediaId] = entry; else delete entries[mediaId];
  seenStore.write(d.storage, { at: prev.at, entries }, service, of);
}

async function round(service: ListService, of: string | null, look: boolean) {
  const d = use();
  if (!(await d.getLink(service, of))) return;
  if (pendingOps(service, of, d.storage).length) await d.flush(service, of);
  const link = look ? await d.liveLink(service, of) : undefined;
  if (!link) return;
  const prev = seenStore.get(d.storage, service, of), changed = await d.changedSince(service, link.userId, prev.at, { token: link.token });
  if (of !== runner.space() || !changed.length) return;
  const entries = { ...prev.entries };
  for (const e of changed) entries[e.mediaId] = e;
  const at = Math.max(prev.at, ...changed.map((e) => e.updatedAt));
  const kept = Object.values(entries).sort((a, b) => b.updatedAt - a.updatedAt).slice(0, 500);
  seenStore.write(d.storage, { at, entries: Object.fromEntries(kept.map((e) => [e.mediaId, e])) }, service, of);
}

export async function noteWatched(videoIds: string[]): Promise<void> {
  const d = use(), of = runner.space(), episodes = videoIds.map(d.listEpisode).filter((e): e is ListEpisode => !!e);
  if (!episodes.length) return;
  let queued = false;
  for (const service of LIST_SERVICES) {
    if (!(await d.getLink(service, of))) continue;
    for (const e of episodes) {
      const mediaId = e[service];
      if (mediaId !== undefined) { enqueue(service, of, { kind: "watched", mediaId, episode: e.episode, total: e.total }, d.storage); queued = true; }
    }
  }
  if (queued) await syncList();
}
