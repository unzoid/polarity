import { useQueries } from "@tanstack/react-query";
import { useEffect, useMemo } from "react";
import { api } from "../api";
import { readCached, writeCached } from "../net/deviceCache";
import { concurrency } from "../net/limiter";
import { keys } from "../net/queryKeys";
import { isRecord, strings } from "../parse";
import type { ContentType } from "../types";
import { uniqueBy } from "./_shared";
import { factsOf, type TitleFacts } from "./libraryView";
import { parseRuntimeMinutes } from "./picker";

export interface TitleRefLike { id: string; type: ContentType; }
export type StoredTitleFacts = TitleFacts & { runtimeMinutes?: number };

const lookup = concurrency(4);
const [FRESH, CACHE_KEY, CACHE_AGE] = [7 * 86_400_000, "library-facts", 90 * 86_400_000];
type Kept = StoredTitleFacts & { at: number };
let kept: Map<string, Kept> | undefined;
let saveTimer: ReturnType<typeof setTimeout> | undefined;

function keptFacts(): Map<string, Kept> {
  if (kept) return kept;
  kept = new Map();
  const raw = readCached(CACHE_KEY, CACHE_AGE)?.data;
  if (!isRecord(raw)) return kept;
  for (const [id, c] of Object.entries(raw)) {
    if (!isRecord(c) || typeof c.at !== "number" || !Array.isArray(c.genres)) continue;
    kept.set(id, {
      at: c.at, genres: strings(c.genres).slice(0, 20),
      ...(typeof c.year === "number" && { year: c.year }),
      ...(typeof c.rating === "number" && { rating: c.rating }),
      ...(typeof c.lastEpisode === "string" && { lastEpisode: c.lastEpisode }),
      ...(typeof c.runtimeMinutes === "number" && Number.isFinite(c.runtimeMinutes) && c.runtimeMinutes > 0 && { runtimeMinutes: c.runtimeMinutes }),
    });
  }
  return kept;
}

function scheduleSave() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => writeCached(CACHE_KEY, Object.fromEntries(keptFacts())), 1500);
}

const factsByMeta = new WeakMap<object, StoredTitleFacts>();
// Track which Meta objects have already been persisted so settling query #k never re-writes queries #1..#(k-1).
const persistedMetas = new WeakSet<object>();
const memoFactsOf = (meta: Parameters<typeof factsOf>[0] & { runtime?: string }): StoredTitleFacts => {
  const hit = factsByMeta.get(meta);
  if (hit) return hit;
  const base = factsOf(meta);
  const mins = parseRuntimeMinutes(meta.runtime);
  const full: StoredTitleFacts = mins !== undefined ? { ...base, runtimeMinutes: mins } : base;
  factsByMeta.set(meta, full);
  return full;
};

export function useTitleFacts(titles: TitleRefLike[], enabled = true): ReadonlyMap<string, StoredTitleFacts> {
  const ids = titles.map((t) => `${t.type}:${t.id}`).join(",");
  const store = keptFacts();
  const missing = useMemo(() => {
    const now = Date.now();
    return uniqueBy(titles.filter((t) => { const k = store.get(t.id); return !k || now - k.at > FRESH; }), (t) => `${t.type}:${t.id}`);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ids]);
  const results = useQueries({
    queries: missing.map((t) => ({ queryKey: keys.meta(t.type, t.id), queryFn: () => lookup(() => api.meta(t.type, t.id)), staleTime: 60 * 60_000, enabled })),
  });
  const stamp = results.map((r) => (r.isSuccess ? "s" : r.isError ? "e" : "-")).join("");
  useEffect(() => {
    let dirty = false;
    const now = Date.now();
    for (let i = 0; i < results.length; i++) {
      const data = results[i].data;
      if (data && !persistedMetas.has(data)) {
        persistedMetas.add(data);
        store.set(missing[i].id, { ...memoFactsOf(data), at: now });
        dirty = true;
      }
    }
    if (dirty) scheduleSave();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stamp]);
  return useMemo(() => {
    const out = new Map<string, StoredTitleFacts>(titles.flatMap((t) => { const k = store.get(t.id); return k ? [[t.id, k]] : []; }));
    results.forEach((r, i) => {
      if (r.data) out.set(missing[i].id, memoFactsOf(r.data));
      else if (r.isError && !out.has(missing[i].id)) out.set(missing[i].id, { genres: [] });
    });
    return out;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ids, stamp]);
}
