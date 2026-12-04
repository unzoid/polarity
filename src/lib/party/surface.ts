import { useSyncExternalStore } from "react";
import { createStore } from "../store";

export type PartySurface = "join" | "menu" | "panel" | "link" | "over" | "discord" | "together" | "friends";

const surfaceStore = createStore<PartySurface | null>(null);

export const openPartySurface = (surface: PartySurface) => void surfaceStore.set(surface);
export const closePartySurface = (surface: PartySurface) => void (surfaceStore.get() === surface && surfaceStore.set(null));
export const { get: getPartySurface, subscribe: onPartySurface, use: usePartySurface } = surfaceStore;

const surfaceSnapshots = new Map<PartySurface, () => boolean>();
function snapshotForSurface(surface: PartySurface): () => boolean {
  let snap = surfaceSnapshots.get(surface);
  if (!snap) {
    snap = () => surfaceStore.get() === surface;
    surfaceSnapshots.set(surface, snap);
  }
  return snap;
}

/** True only while `surface` is open; unrelated surfaces opening or closing never re-render this hook. */
export function usePartySurfaceIs(surface: PartySurface): boolean {
  return useSyncExternalStore(onPartySurface, snapshotForSurface(surface));
}
export const setJoinPartyOpen = (open: boolean) => (open ? openPartySurface("join") : closePartySurface("join"));
export const useJoinPartyOpen = () => usePartySurfaceIs("join");
export const setPartyMenuOpen = (open: boolean) => (open ? openPartySurface("menu") : closePartySurface("menu"));
export const usePartyMenuOpen = () => usePartySurfaceIs("menu");
