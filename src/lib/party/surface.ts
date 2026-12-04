import { createStore } from "../store";

export type PartySurface = "join" | "menu" | "panel" | "link" | "over" | "discord" | "together" | "friends";

const surfaceStore = createStore<PartySurface | null>(null);

export const openPartySurface = (surface: PartySurface) => void surfaceStore.set(surface);
export const closePartySurface = (surface: PartySurface) => void (surfaceStore.get() === surface && surfaceStore.set(null));
export const { get: getPartySurface, subscribe: onPartySurface, use: usePartySurface } = surfaceStore;

export const setJoinPartyOpen = (open: boolean) => (open ? openPartySurface("join") : closePartySurface("join"));
export const useJoinPartyOpen = () => usePartySurface() === "join";
export const setPartyMenuOpen = (open: boolean) => (open ? openPartySurface("menu") : closePartySurface("menu"));
export const usePartyMenuOpen = () => usePartySurface() === "menu";
