import { getPrefs } from "../settings/prefs";
import { createStoredState } from "../store";

const MAX = 5;
const store = createStoredState<string[]>("polar.recentSearches", {
  parse: (raw) => (Array.isArray(raw) ? raw.filter((s): s is string => typeof s === "string").slice(0, MAX) : []),
  fallback: () => [],
});

export function addRecentSearch(query: string) {
  const q = query.trim();
  if (q.length < 2 || !getPrefs().saveRecentSearches) return;
  const recent = store.get();
  if (recent[0] === q) return;
  store.set([q, ...recent.filter((s) => s.toLowerCase() !== q.toLowerCase())].slice(0, MAX));
}

export const clearRecentSearches = () => store.set([]);
export const useRecentSearches = store.use;
