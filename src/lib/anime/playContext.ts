import { parseVideoId, titleOfVideo } from "../library/identity";
import { count, isRecord, listOf, storedJson, strings } from "../parse";

interface EpisodeIds { n: number; mal?: number; kitsu?: number; abs?: number; al?: number; of?: number }
interface TitleContext { mal?: number; kitsu?: number; eps: Record<string, EpisodeIds | number>; names?: Record<string, string[]>; fillers?: string[]; filler?: number[]; at: number }
type Saved = Record<string, TitleContext>;

export interface ListEpisode { anilist?: number; mal?: number; episode: number; total: number | null }
export interface EpisodeContext { mal?: number; kitsu?: number; episode: number }
export type LinedEpisode = [videoId: string, n: number, absolute?: number];
export interface KeyValue { getItem(key: string): string | null; setItem(key: string, value: string): void }

const [MAX_TITLES, MAX_NAMES, STORAGE] = [300, 3, "polar.animePlayContext.v1"];
const fillerSetCache = new WeakMap<string[], Set<string>>();

function hasFillerId(fillers: string[], videoId: string): boolean {
  if (fillers.length <= 8) return fillers.includes(videoId);
  let set = fillerSetCache.get(fillers);
  if (!set) {
    set = new Set(fillers);
    fillerSetCache.set(fillers, set);
  }
  return set.has(videoId);
}

/** Lazy localStorage-backed map with LRU eviction by timestamp. */
export function lruStore<V>(storage: KeyValue | undefined, key: string, max: number, read: (v: unknown) => Record<string, V>, atOf: (v: V) => number) {
  let cache: Record<string, V> | undefined;
  const load = (): Record<string, V> => (cache ??= read(storedJson(storage, key)));
  const save = () => {
    const all = load();
    const keys = Object.keys(all);
    if (keys.length > max) for (const k of keys.sort((a, b) => atOf(all[b]) - atOf(all[a])).slice(max)) delete all[k];
    try { storage?.setItem(key, JSON.stringify(all)); } catch { /* Best-effort persistence on this device. */ }
  };
  return { load, save };
}

export const sameWithinDay = <T extends { at: number }>(old: T | undefined, next: T, now: number) =>
  !!old && JSON.stringify({ ...old, at: 0 }) === JSON.stringify({ ...next, at: 0 }) && now - old.at < 86_400_000;

const defined = <T extends Record<string, unknown>>(obj: T) => Object.fromEntries(Object.entries(obj).filter(([, v]) => v !== undefined)) as Partial<T>;
const optCounts = <K extends string>(src: Record<string, unknown>, keys: readonly K[]) =>
  defined(Object.fromEntries(keys.map((k) => [k, count(src[k])])) as Record<K, number | undefined>);

const readEpisode = (v: unknown): EpisodeIds | number | undefined => {
  if (!isRecord(v)) return count(v);
  const n = count(v.n);
  return n === undefined ? undefined : { n, ...optCounts(v, ["mal", "kitsu", "abs", "al", "of"] as const) };
};

function readSaved(v: unknown): Saved {
  if (!isRecord(v)) return {};
  const out: Saved = {};
  for (const [title, t] of Object.entries(v)) {
    if (!isRecord(t)) continue;
    const eps = Object.fromEntries(Object.entries(isRecord(t.eps) ? t.eps : {}).flatMap(([vid, raw]) => { const e = readEpisode(raw); return e !== undefined ? [[vid, e]] : []; }));
    const [filler, fillers] = [listOf(t.filler, count), strings(t.fillers)];
    const names = Object.fromEntries(Object.entries(isRecord(t.names) ? t.names : {}).flatMap(([al, list]) => {
      const kept = strings(list).slice(0, MAX_NAMES);
      return count(Number(al)) !== undefined && kept.length ? [[al, kept]] : [];
    }));
    out[title] = { ...optCounts(t, ["mal", "kitsu"] as const), eps, ...(Object.keys(names).length && { names }), ...(fillers.length && { fillers }), ...(filler.length && { filler }), at: count(t.at) ?? 0 };
  }
  return out;
}

function fitting(episodes: LinedEpisode[], total: number | undefined): LinedEpisode[] {
  const [byVideo, byNumber] = [new Map<string, number>(), new Map<number, number>()];
  for (const [v, n] of episodes) { byVideo.set(v, (byVideo.get(v) ?? 0) + 1); byNumber.set(n, (byNumber.get(n) ?? 0) + 1); }
  return episodes.filter(([v, n]) => byVideo.get(v) === 1 && byNumber.get(n) === 1 && n >= 1 && (total === undefined || n <= total));
}

export interface RememberEntry {
  ids: { mal?: number; kitsu?: number; anilist?: number; count?: number; names?: string[] };
  episodes: LinedEpisode[];
}

export function playContextStore(storage: KeyValue | undefined, now: () => number = Date.now) {
  const { load, save } = lruStore(storage, STORAGE, MAX_TITLES, readSaved, (t) => t.at);
  const ctxOf = (videoId: string) => load()[titleOfVideo(videoId)];
  const epObj = (videoId: string) => { const e = ctxOf(videoId)?.eps[videoId]; return typeof e === "object" ? e : undefined; };
  const idsOf = (ctx: TitleContext | undefined, videoId: string): EpisodeIds | undefined => {
    const [v, e] = [parseVideoId(videoId), ctx?.eps[videoId]];
    if (typeof e === "object") return e;
    if (v?.title.kind === "kitsu" && v.episode !== undefined) return { n: v.episode, mal: ctx?.mal, kitsu: Number(v.title.value) };
    return e === undefined ? undefined : { n: e, mal: ctx?.mal };
  };

  const applyOne = (
    all: Saved,
    titleId: string,
    ids: RememberEntry["ids"],
    episodes: LinedEpisode[],
    preserveTopIds: boolean,
  ): boolean => {
    const storeOne = (targetId: string, targetEps: LinedEpisode[]) => {
      const old = all[targetId];
      const sameEntry = (e: EpisodeIds) => (ids.kitsu !== undefined ? e.kitsu === ids.kitsu : ids.mal !== undefined && e.kitsu === undefined && e.mal === ids.mal);
      const eps: TitleContext["eps"] = {};
      for (const [video, e] of Object.entries(old?.eps ?? {})) if (typeof e === "object" && !sameEntry(e)) eps[video] = e;
      for (const [videoId, n, abs] of fitting(targetEps, ids.count)) eps[videoId] = { n, ...defined({ mal: ids.mal, kitsu: ids.kitsu, abs, al: ids.anilist, of: ids.count }) };
      const topMal = preserveTopIds ? (old?.mal ?? ids.mal) : ids.mal;
      const topKitsu = preserveTopIds ? (old?.kitsu ?? ids.kitsu) : ids.kitsu;
      const next: TitleContext = { ...defined({ mal: topMal, kitsu: topKitsu }), eps, at: now() };
      const names = { ...old?.names };
      if (ids.anilist !== undefined) delete names[ids.anilist];
      if (ids.anilist !== undefined && ids.names?.length && targetEps.some(([, n, abs]) => abs !== undefined && abs > n)) names[ids.anilist] = ids.names.slice(0, MAX_NAMES);
      const entries = new Set(Object.values(eps).flatMap((e) => (typeof e === "object" && e.al !== undefined ? [String(e.al)] : [])));
      for (const al of Object.keys(names)) if (!entries.has(al)) delete names[al];
      if (Object.keys(names).length) next.names = names;
      if (old?.fillers) next.fillers = old.fillers;
      if (sameWithinDay(old, next, now())) return false;
      all[targetId] = next;
      return true;
    };
    let dirty = storeOne(titleId, episodes);
    const foreign = new Map<string, LinedEpisode[]>();
    for (const ep of episodes) {
      const vt = titleOfVideo(ep[0]);
      if (vt !== titleId) {
        let bucket = foreign.get(vt);
        if (!bucket) foreign.set(vt, (bucket = []));
        bucket.push(ep);
      }
    }
    for (const [vt, bucket] of foreign) {
      if (storeOne(vt, bucket)) dirty = true;
    }
    return dirty;
  };

  return {
    remember(titleId: string, ids: RememberEntry["ids"], episodes: LinedEpisode[]) {
      const all = load();
      if (applyOne(all, titleId, ids, episodes, false)) save();
    },
    rememberMany(titleId: string, entries: readonly RememberEntry[]) {
      if (!entries.length) return;
      const all = load();
      let dirty = false;
      for (let i = 0; i < entries.length; i++) {
        const { ids, episodes } = entries[i];
        if (applyOne(all, titleId, ids, episodes, i > 0)) dirty = true;
      }
      if (dirty) save();
    },
    filler(titleId: string, shown: string[], filler: string[]) {
      const ctx = (load()[titleId] ??= { eps: {}, at: now() });
      const gone = new Set(shown);
      const next = [...new Set([...(ctx.fillers ?? []).filter((v) => !gone.has(v)), ...filler])].sort();
      if (JSON.stringify(ctx.fillers ?? []) === JSON.stringify(next) && !ctx.filler) return;
      delete ctx.filler;
      next.length ? (ctx.fillers = next) : delete ctx.fillers;
      save();
    },
    episode: (videoId: string): EpisodeContext | undefined => { const ids = idsOf(ctxOf(videoId), videoId); return ids && { mal: ids.mal, kitsu: ids.kitsu, episode: ids.n }; },
    listEpisode: (videoId: string): ListEpisode | undefined => {
      const e = epObj(videoId);
      return !e || (e.al === undefined && e.mal === undefined) ? undefined : { ...defined({ anilist: e.al, mal: e.mal }), episode: e.n, total: e.of ?? null };
    },
    altIds(videoId: string): string[] | undefined {
      const v = parseVideoId(videoId);
      if (v?.title.kind !== "imdb") return undefined;
      const ctx = load()[v.title.value];
      if (v.episode === undefined) return ctx?.kitsu ? [`kitsu:${ctx.kitsu}`] : undefined;
      const e = ctx?.eps[videoId];
      return typeof e === "object" && e.kitsu ? [`kitsu:${e.kitsu}:${e.n}`] : undefined;
    },
    absolute: (videoId: string): number | undefined => epObj(videoId)?.abs,
    seasonNames: (videoId: string): string[] | undefined => { const e = epObj(videoId); return e?.al !== undefined ? ctxOf(videoId)?.names?.[e.al] : undefined; },
    isFiller(videoId: string): boolean {
      const ctx = ctxOf(videoId);
      if (ctx?.fillers && hasFillerId(ctx.fillers, videoId)) return true;
      const e = ctx?.eps[videoId];
      return typeof e === "number" && !!ctx?.filler?.includes(e);
    },
  };
}

export const playContext = playContextStore(typeof localStorage === "undefined" ? undefined : localStorage);
