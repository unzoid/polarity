import { useSyncExternalStore } from "react";
import { storeLocal } from "../errors";
import { storedJson } from "../parse";
import { getPrefs } from "../settings/prefs";
import { createListeners } from "../store";

const MAX = 5;
const LOCAL = "local";
const LEGACY_KEY = "polar.recentSearches";
const storageKey = (space: string) => `polar.recentSearches.${space}`;

function safeLocalStorage(): Storage | undefined {
  try {
    return typeof localStorage === "undefined" ? undefined : localStorage;
  } catch {
    return undefined;
  }
}

const parse = (raw: unknown): string[] =>
  Array.isArray(raw) ? raw.filter((s): s is string => typeof s === "string").slice(0, MAX) : [];

function load(space: string): string[] {
  const storage = safeLocalStorage();
  const raw = storedJson(storage, storageKey(space));
  if (raw !== undefined) return parse(raw);
  if (space === LOCAL) {
    const legacy = storedJson(storage, LEGACY_KEY);
    if (legacy !== undefined) return parse(legacy);
  }
  return [];
}

let spaceId = LOCAL;
let items: string[] = load(spaceId);
const listeners = createListeners();

function persist(next: string[]) {
  items = next;
  const storage = safeLocalStorage();
  if (storage) storeLocal(storageKey(spaceId), JSON.stringify(next), storage);
  listeners.emit();
}

export function setRecentSearchesSpace(space: string | null): void {
  const id = space ?? LOCAL;
  if (id === spaceId) return;
  spaceId = id;
  items = load(spaceId);
  listeners.emit();
}

export function forgetRecentSearches(space: string): void {
  if (space === LOCAL) return;
  try {
    safeLocalStorage()?.removeItem(storageKey(space));
  } catch {
    // ignore
  }
  if (space === spaceId) setRecentSearchesSpace(null);
}

export function addRecentSearch(query: string) {
  const q = query.trim();
  if (q.length < 2 || !getPrefs().saveRecentSearches) return;
  if (items[0] === q) return;
  persist([q, ...items.filter((s) => s.toLowerCase() !== q.toLowerCase())].slice(0, MAX));
}

export function clearRecentSearches() {
  if (spaceId === LOCAL) {
    try { safeLocalStorage()?.removeItem(LEGACY_KEY); } catch { /* ignore */ }
  }
  if (items.length) persist([]);
}

const getSnapshot = () => items;
export const useRecentSearches = (): string[] => useSyncExternalStore(listeners.subscribe, getSnapshot, getSnapshot);
