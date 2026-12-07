import { createStore } from "../store";
import type { SmartPivot } from "../types";

export type SearchPhase = "idle" | "searching" | "settled";
export interface SearchActivity { phase: SearchPhase; doneSeq: number }

const textStore = createStore("");
export const setSearchText = (next: string) => void textStore.set(next);
export const useSearchText = textStore.use;

/**
 * Active "Like X, but …" pivot anchor launched from CardMenu / TitleView / ExactTitle results.
 * Kept alongside `searchText` so the search field holds only the optional modifier (e.g. "funnier", "90s").
 */
const pivotStore = createStore<SmartPivot | null>(null);
export function setSearchPivot(next: SmartPivot | null) {
  const cur = pivotStore.get();
  if (
    cur === next ||
    (cur && next && cur.anchorId === next.anchorId && cur.anchorTitle === next.anchorTitle && cur.modifier === next.modifier)
  ) {
    return;
  }
  pivotStore.set(next);
}
export const clearSearchPivot = () => setSearchPivot(null);
export const useSearchPivot = pivotStore.use;

/** Launches Search pre-loaded with a removable `[Like: <Title> ×]` pivot chip and clears old query text. */
export function launchSimilarSearch(anchorId: string, anchorTitle: string, modifier = "") {
  setSearchPivot({ anchorId, anchorTitle, modifier });
  setSearchText(modifier);
}

const activityStore = createStore<SearchActivity>({ phase: "idle", doneSeq: 0 });
export const getSearchPhase = (): SearchPhase => activityStore.get().phase;
export function setSearchPhase(phase: SearchPhase, triggerDone = false) {
  const cur = activityStore.get();
  const doneSeq = triggerDone ? cur.doneSeq + 1 : cur.doneSeq;
  if (cur.phase !== phase || cur.doneSeq !== doneSeq) activityStore.set({ phase, doneSeq });
}
export const useSearchActivity = activityStore.use;

export const FOCUS_SEARCH_EVENT = "polar:focus-search";
export const focusSearch = () => window.dispatchEvent(new Event(FOCUS_SEARCH_EVENT));
export const searchMinLength = (q: string) => (/[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]/.test(q) ? 1 : 2);
