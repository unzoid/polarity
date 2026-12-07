import { useSyncExternalStore } from "react";
import { createStore } from "../store";
import type { PageId } from "./pages";

/** The settings overlay: open from anywhere, on a given page, or with none where it was left. */
const store = createStore<{ open: boolean; page: PageId | null; embedded: boolean; settingId: string | null }>({
  open: false,
  page: null,
  embedded: false,
  settingId: null,
});

export function openSettings(page?: string, opts?: { embedded?: boolean; settingId?: string }) {
  store.set((cur) => ({
    open: true,
    page: (page as PageId) ?? null,
    embedded: opts?.embedded ?? (cur.open ? cur.embedded : false),
    settingId: opts?.settingId ?? null,
  }));
}

export function closeSettings() {
  if (store.get().open) store.set((s) => ({ ...s, open: false, embedded: false, settingId: null }));
}

export const isSettingsOpen = () => store.get().open;
export const useSettingsOverlay = store.use;
export const useSettingsOpen = () => useSyncExternalStore(store.subscribe, isSettingsOpen);
