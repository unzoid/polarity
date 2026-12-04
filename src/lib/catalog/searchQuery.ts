import { createStore } from "../store";

export type SearchPhase = "idle" | "searching" | "settled";
export interface SearchActivity { phase: SearchPhase; doneSeq: number }

const textStore = createStore("");
export const setSearchText = (next: string) => void textStore.set(next);
export const useSearchText = textStore.use;

const activityStore = createStore<SearchActivity>({ phase: "idle", doneSeq: 0 });
export function setSearchPhase(phase: SearchPhase, triggerDone = false) {
  const cur = activityStore.get();
  const doneSeq = triggerDone ? cur.doneSeq + 1 : cur.doneSeq;
  if (cur.phase !== phase || cur.doneSeq !== doneSeq) activityStore.set({ phase, doneSeq });
}
export const useSearchActivity = activityStore.use;

export const FOCUS_SEARCH_EVENT = "polar:focus-search";
export const focusSearch = () => window.dispatchEvent(new Event(FOCUS_SEARCH_EVENT));
export const searchMinLength = (q: string) => (/[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]/.test(q) ? 1 : 2);
