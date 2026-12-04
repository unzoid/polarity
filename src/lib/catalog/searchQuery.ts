import { useSyncExternalStore } from "react";
import type { SmartPivot } from "../types";

/**
 * The search text, shared between the navbar's search field (where you type)
 * and the Search page (which shows results for it).
 */
let text = "";
const listeners = new Set<() => void>();

export function setSearchText(next: string) {
  if (next === text) return;
  text = next;
  listeners.forEach((l) => l());
}

export function useSearchText() {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => text,
  );
}

/**
 * Active "Like X, but …" pivot anchor launched from CardMenu / TitleView / ExactTitle results.
 * Kept alongside `searchText` so the search field holds only the optional modifier (e.g. "funnier", "90s").
 */
let pivot: SmartPivot | null = null;
const pivotListeners = new Set<() => void>();

export function setSearchPivot(next: SmartPivot | null) {
  if (
    pivot === next ||
    (pivot && next && pivot.anchorId === next.anchorId && pivot.anchorTitle === next.anchorTitle && pivot.modifier === next.modifier)
  ) {
    return;
  }
  pivot = next;
  pivotListeners.forEach((l) => l());
}

export function clearSearchPivot() {
  setSearchPivot(null);
}

export function useSearchPivot(): SmartPivot | null {
  return useSyncExternalStore(
    (l) => {
      pivotListeners.add(l);
      return () => pivotListeners.delete(l);
    },
    () => pivot,
  );
}

/** Launches Search pre-loaded with a removable `[Like: <Title> ×]` pivot chip and clears old query text. */
export function launchSimilarSearch(anchorId: string, anchorTitle: string, modifier = "") {
  setSearchPivot({ anchorId, anchorTitle, modifier });
  setSearchText(modifier);
}

/** Live smart-search indicator shared between the results page and the navbar search pill. */
export type SearchPhase = "idle" | "searching" | "settled";

export interface SearchActivity {
  phase: SearchPhase;
  /** Increments once when a semantic/fuzzy query settles after typing & fetches finish. */
  doneSeq: number;
}

let activity: SearchActivity = { phase: "idle", doneSeq: 0 };
const activityListeners = new Set<() => void>();

export function setSearchPhase(phase: SearchPhase, triggerDone = false) {
  const doneSeq = triggerDone ? activity.doneSeq + 1 : activity.doneSeq;
  if (activity.phase === phase && activity.doneSeq === doneSeq) return;
  activity = { phase, doneSeq };
  activityListeners.forEach((l) => l());
}

export function useSearchActivity(): SearchActivity {
  return useSyncExternalStore(
    (l) => {
      activityListeners.add(l);
      return () => activityListeners.delete(l);
    },
    () => activity,
  );
}

/** Asks the navbar to open and focus its search field (Ctrl K, "/"). */
export const FOCUS_SEARCH_EVENT = "polar:focus-search";
export const focusSearch = () => window.dispatchEvent(new Event(FOCUS_SEARCH_EVENT));

/**
 * How long a query has to be before it's searched: two characters, since one Latin letter matches
 * half the catalog; one in Chinese, Japanese or Korean, where a title can be a single character.
 */
export const searchMinLength = (q: string) => (/[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]/.test(q) ? 1 : 2);
