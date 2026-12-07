import { useSyncExternalStore } from "react";
import type { RemotePlaylist } from "../account/backend";
import { storeLocal } from "../errors";
import { count, contentType, isRecord, listOf, str, storedJson, strings } from "../parse";
import { createListeners } from "../store";
import type { MetaPreview } from "../types";
import { uniqueBy } from "./_shared";
import { decodeItems, encodeItems, fromHex, toHex, type PlaylistRef } from "./playlistCodec";

export interface PlaylistItem extends PlaylistRef { name?: string; poster?: string; }
export interface Space { playlists: Playlist[]; dirty: string[]; pulledAt: string | null; }
export interface Playlist { id: string; name: string; items: PlaylistItem[]; updatedAt: number; deleted?: boolean; packed?: string; }

export const MAX_PLAYLIST_ITEMS = 500;
export const MAX_PLAYLISTS = 100;
const [LOCAL, HEX] = ["local", /^\\x([0-9a-f]{2})*$/i];
const storageKey = (space: string) => `polar.playlists.${space}`;
const load = (space: string): Space => readSpace(storedJson(localStorage, storageKey(space)));

export function readPlaylistItem(v: unknown): PlaylistItem | undefined {
  if (!isRecord(v)) return;
  const [id, type, name, poster] = [str(v.id), contentType(v.type), str(v.name), str(v.poster)];
  return id && type ? { id, type, ...(name && { name }), ...(poster && { poster }) } : undefined;
}

function readPlaylist(v: unknown): Playlist | undefined {
  if (!isRecord(v)) return;
  const id = str(v.id);
  if (!id) return;
  const packed = str(v.packed);
  return {
    id, name: str(v.name) ?? "", items: listOf(v.items, readPlaylistItem), updatedAt: count(v.updatedAt) ?? 0,
    ...(v.deleted === true && { deleted: true }),
    ...(packed && HEX.test(packed) && { items: [], packed }),
  };
}

export function readSpace(v: unknown): Space {
  if (!isRecord(v)) return { playlists: [], dirty: [], pulledAt: null };
  const playlists = listOf(v.playlists, readPlaylist);
  const ids = new Set(playlists.map((p) => p.id));
  return { playlists, dirty: strings(v.dirty).filter((id) => ids.has(id)), pulledAt: str(v.pulledAt) ?? null };
}

let spaceId = LOCAL;
let state = load(spaceId);
const visibleOf = (s: Space) => s.playlists.filter((p) => !p.deleted).sort((a, b) => b.updatedAt - a.updatedAt);
let visible: Playlist[] = visibleOf(state);
const listeners = createListeners();
let onChange: (() => void) | null = null;

function publish(next: Space) {
  state = next;
  visible = visibleOf(next);
  storeLocal(storageKey(spaceId), JSON.stringify(next));
  listeners.emit();
}

const mutate = (next: Space) => {
  publish(next);
  onChange?.();
};
const spaceState = (space: string) => (space === spaceId ? state : load(space));
const saveSpace = (space: string, next: Space) => (space === spaceId ? publish(next) : storeLocal(storageKey(space), JSON.stringify(next)));
const withDirty = (dirty: string[], ids: string[]) => [...new Set([...dirty, ...ids])];
const toItem = ({ id, type, name, poster }: MetaPreview): PlaylistItem => ({ id, type, name, poster });
const stripControl = (name: string) => name.replace(/[\u0000-\u001f\u007f-\u009f]+/g, " ").trim().slice(0, 60);
const cleanName = (name: string) => stripControl(name) || "Untitled Playlist";

export const onPlaylistChange = (cb: () => void) => void (onChange = cb);
export const usePlaylists = () => useSyncExternalStore(listeners.subscribe, () => visible);

export function setPlaylistSpace(space: string | null) {
  const id = space ?? LOCAL;
  if (id !== spaceId) publish(load((spaceId = id)));
}

export function forgetPlaylists(space: string) {
  if (space === LOCAL) return;
  localStorage.removeItem(storageKey(space));
  if (space === spaceId) setPlaylistSpace(null);
}

export function importLocalPlaylists(into: string) {
  if (into === LOCAL) return;
  const target = spaceState(into);
  const have = new Set(target.playlists.map((p) => p.id));
  const added = load(LOCAL).playlists.filter((p) => !p.deleted && !have.has(p.id));
  saveSpace(into, { ...target, playlists: [...target.playlists, ...added], dirty: withDirty(target.dirty, added.map((p) => p.id)) });
}

function change(id: string, update: (p: Playlist) => Playlist | null) {
  const current = state.playlists.find((p) => p.id === id);
  const next = current && update(current);
  if (!next) return;
  mutate({
    ...state,
    playlists: state.playlists.map((p) => (p.id === id ? { ...next, updatedAt: Math.max(Date.now(), p.updatedAt + 1) } : p)),
    dirty: withDirty(state.dirty, [id]),
  });
}

export const createPlaylist = (name: string, first?: MetaPreview): Playlist | null => createPlaylistOf(name, first ? [first] : []);

export function createPlaylistOf(name: string, titles: MetaPreview[]): Playlist | null {
  if (visible.length >= MAX_PLAYLISTS) return null;
  const items = uniqueBy(titles, (t) => t.id).slice(0, MAX_PLAYLIST_ITEMS).map(toItem);
  const playlist: Playlist = { id: crypto.randomUUID(), name: cleanName(name), items, updatedAt: Date.now() };
  mutate({ ...state, playlists: [...state.playlists, playlist], dirty: [...state.dirty, playlist.id] });
  return playlist;
}

export const renamePlaylist = (id: string, name: string) =>
  change(id, (p) => {
    const next = stripControl(name);
    return next && next !== p.name ? { ...p, name: next } : null;
  });

export const addToPlaylist = (id: string, item: MetaPreview) =>
  change(id, (p) =>
    p.packed || p.items.some((i) => i.id === item.id) || p.items.length >= MAX_PLAYLIST_ITEMS ? null : { ...p, items: [...p.items, toItem(item)] },
  );

export const removeFromPlaylist = (id: string, itemId: string) => removeManyFromPlaylist(id, [itemId]);

export const removeManyFromPlaylist = (id: string, itemIds: readonly string[]) =>
  change(id, (p) => {
    if (p.packed || !itemIds.length) return null;
    const gone = new Set(itemIds);
    const items = p.items.filter((i) => !gone.has(i.id));
    return items.length === p.items.length ? null : { ...p, items };
  });

export const reorderPlaylist = (id: string, items: readonly PlaylistItem[]) =>
  change(id, (p) => {
    if (p.packed || p.deleted) return null;
    const next = uniqueBy(items, (i) => i.id)
      .slice(0, MAX_PLAYLIST_ITEMS)
      .map(({ id: itemId, type, name, poster }) => ({
        id: itemId,
        type,
        ...(name && { name }),
        ...(poster && { poster }),
      }));
    const currentIds = new Set(p.items.map((i) => i.id));
    if (next.length !== p.items.length || next.length !== currentIds.size) return null;
    if (next.some((item) => !currentIds.has(item.id))) return null;
    if (next.every((item, i) => item.id === p.items[i].id)) return null;
    return { ...p, items: next };
  });

export const deletePlaylist = (id: string) => deletePlaylists([id]);

export function deletePlaylists(ids: readonly string[]) {
  if (!ids.length) return;
  const gone = new Set(ids);
  const now = Date.now();
  const touched: string[] = [];
  const playlists = state.playlists.map((p) => {
    if (!gone.has(p.id)) return p;
    touched.push(p.id);
    const { packed: _, ...rest } = p;
    return { ...rest, items: [], deleted: true, updatedAt: Math.max(now, p.updatedAt + 1) };
  });
  if (touched.length) mutate({ ...state, playlists, dirty: withDirty(state.dirty, touched) });
}

export function importPlaylists(incoming: { id: string; name: string; updatedAt: number; items: PlaylistItem[] }[]): number {
  const byId = new Map(state.playlists.map((p) => [p.id, p]));
  let live = visible.length;
  const changed: string[] = [];
  for (const p of incoming) {
    const kept = byId.get(p.id);
    if (kept && kept.updatedAt >= p.updatedAt) continue;
    if ((!kept || kept.deleted) && live >= MAX_PLAYLISTS) continue;
    if (!kept || kept.deleted) live++;
    byId.set(p.id, { id: p.id, name: cleanName(p.name), items: p.items.slice(0, MAX_PLAYLIST_ITEMS), updatedAt: p.updatedAt });
    changed.push(p.id);
  }
  if (changed.length) mutate({ ...state, playlists: [...byId.values()], dirty: withDirty(state.dirty, changed) });
  return changed.length;
}

export function playlistChanges(space = spaceId): { space: string; rows: RemotePlaylist[]; receipt: Map<string, number> } {
  const s = spaceState(space);
  const byId = new Map(s.playlists.map((p) => [p.id, p]));
  const rows = s.dirty.flatMap((id) => {
    const p = byId.get(id);
    return p ? [{ id: p.id, name: p.name, items: p.packed ? fromHex(p.packed) : encodeItems(p.items), deleted: !!p.deleted, updatedAt: p.updatedAt }] : [];
  });
  return { space, rows, receipt: new Map(rows.map((r) => [r.id, r.updatedAt])) };
}
export function markPlaylistsPushed(space: string, receipt: Map<string, number>) {
  if (!receipt.size || (space !== spaceId && localStorage.getItem(storageKey(space)) === null)) return;
  const s = spaceState(space);
  const byId = new Map(s.playlists.map((p) => [p.id, p]));
  saveSpace(space, { ...s, dirty: s.dirty.filter((id) => receipt.get(id) !== byId.get(id)?.updatedAt) });
}
export const unpushedPlaylists = (space: string) => spaceState(space).dirty.length;
export const playlistsPulledAt = (space: string) => (space === spaceId ? state.pulledAt : null);

export function applyRemotePlaylists(space: string, remote: RemotePlaylist[], cursor: string | null) {
  if (space !== spaceId) return;
  const byId = new Map(state.playlists.map((p) => [p.id, p]));
  const overwritten = new Set<string>();
  for (const r of remote) {
    const local = byId.get(r.id);
    if (local && local.updatedAt >= r.updatedAt) continue;
    overwritten.add(r.id);
    const known = new Map(local?.items.map((i) => [i.id, i]));
    const refs = r.deleted ? [] : decodeItems(r.items);
    byId.set(r.id, {
      id: r.id, name: r.name, updatedAt: r.updatedAt,
      items: refs?.map((ref) => ({ ...known.get(ref.id), ...ref })) ?? [],
      deleted: r.deleted || undefined,
      ...(!refs && { packed: toHex(r.items) }),
    });
  }
  const dirty = overwritten.size ? state.dirty.filter((id) => !overwritten.has(id)) : state.dirty;
  publish({ ...state, playlists: [...byId.values()], dirty, pulledAt: cursor });
}
