import { t } from "../i18n";
import { createStore } from "../store";
import type { Manifest } from "../types";

export type AddonOffer =
  | { id: number; step: "loading"; manifestUrl: string }
  | { id: number; step: "confirm" | "installing"; manifestUrl: string; name: string; description?: string }
  | { id: number; step: "error"; manifestUrl: string; error: string };

export interface OfferDeps {
  preview: (url: string) => Promise<Pick<Manifest, "name" | "description">>;
  install: (url: string) => Promise<unknown>;
}

const offerStore = createStore<AddonOffer | null>(null);
const noteStore = createStore<{ id: number; text: string } | null>(null);
let nextId = 1;

const clip = (text: string | undefined, max: number) => (text && text.length > max ? `${text.slice(0, max - 1).trimEnd()}…` : text);
const describe = (e: unknown) =>
  e && typeof e === "object" && "message" in e && typeof e.message === "string" && e.message ? e.message : t("errors.addonUnreachable");

export function offerAddon(manifestUrl: string, deps: OfferDeps) {
  const id = nextId++;
  offerStore.set({ id, step: "loading", manifestUrl });
  void deps.preview(manifestUrl).then(
    (m) =>
      offerStore.get()?.id === id &&
      offerStore.set({ id, step: "confirm", manifestUrl, name: clip(m.name?.trim(), 80) || t("common.unnamedAddon"), description: clip(m.description?.trim(), 500) || undefined }),
    (e) => offerStore.get()?.id === id && offerStore.set({ id, step: "error", manifestUrl, error: describe(e) }),
  );
}

export async function confirmAddon(id: number, deps: OfferDeps): Promise<string | null> {
  const asked = offerStore.get();
  if (asked?.step !== "confirm" || asked.id !== id) return null;
  offerStore.set({ ...asked, step: "installing" });
  try {
    await deps.install(asked.manifestUrl);
  } catch (e) {
    if (offerStore.get()?.id === asked.id) offerStore.set({ id: asked.id, step: "error", manifestUrl: asked.manifestUrl, error: describe(e) });
    return null;
  }
  if (offerStore.get()?.id === asked.id) offerStore.set(null);
  return asked.name;
}

export const dismissAddonOffer = () => void offerStore.set(null);
export const getAddonOffer = offerStore.get;
export const useAddonOffer = offerStore.use;

export const showLinkNote = (text: string) => void noteStore.set({ id: nextId++, text });
export const clearLinkNote = (id: number) => { if (noteStore.get()?.id === id) noteStore.set(null); };
export const useLinkNote = noteStore.use;
