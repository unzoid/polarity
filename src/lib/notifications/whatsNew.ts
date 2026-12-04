import type { ContentType, Video } from "../types";

export interface ShowMemory { known: string[]; seasons: number[]; since: number; notifiedDay?: string }
export interface Show { id: string; type: ContentType; name: string; videos: readonly Video[] }
export type NewsKind = "episodes" | "season";
export interface News { kind: NewsKind; show: Show; videos: Video[]; season?: number }
export interface Wanted { episodes: boolean; seasons: boolean }
export interface Planned { at: number; news: News; memory: ShowMemory }

const DAY_RE = /^(\d{4})-(\d{2})-(\d{2})(?:T00:00(?::00(?:\.0+)?)?(?:Z|[+-]00:?00)?)?$/;

export function outAt(released?: string): number | null {
  if (!released) return null;
  const m = DAY_RE.exec(released);
  if (m) return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime();
  const t = new Date(released).getTime();
  return Number.isNaN(t) ? null : t;
}

export function localDay(t: number): string {
  const d = new Date(t), pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

const isOut = (v: Video, now: number) => { const t = outAt(v.released); return t != null && t <= now; };
const regularSeasons = (videos: readonly Video[]) => [...new Set(videos.filter((v) => v.season > 0).map((v) => v.season))].sort((a, b) => a - b);

export function firstLook(show: Show, now: number): ShowMemory {
  const out = show.videos.filter((v) => isOut(v, now));
  return { known: out.map((v) => v.id), seasons: regularSeasons(out), since: now };
}

function remember(memory: ShowMemory, videos: readonly Video[]): ShowMemory {
  if (!videos.length) return memory;
  return {
    ...memory,
    known: [...new Set([...memory.known, ...videos.map((v) => v.id)])],
    seasons: [...new Set([...memory.seasons, ...regularSeasons(videos)])].sort((a, b) => a - b),
  };
}

export function whatsNew(show: Show, memory: ShowMemory | undefined, now: number, wanted: Wanted): { news?: News; memory: ShowMemory } {
  if (!memory) return { memory: firstLook(show, now) };
  const today = localDay(now), known = new Set(memory.known);
  const fresh = show.videos.filter((v) => !known.has(v.id) && isOut(v, now));
  if (!fresh.length) return { memory };

  const stale = fresh.filter((v) => (outAt(v.released) ?? 0) < memory.since);
  const recent = fresh.filter((v) => !stale.includes(v));
  if (!recent.length || memory.notifiedDay === today) return { memory: remember(memory, stale) };

  const seasonsBefore = new Set(memory.seasons);
  const newSeasons = regularSeasons(recent).filter((s) => !seasonsBefore.has(s));
  const kind: NewsKind | undefined = newSeasons.length && wanted.seasons ? "season" : wanted.episodes ? "episodes" : undefined;
  const after = remember(memory, fresh);
  if (!kind) return { memory: after };
  return { news: { kind, show, videos: recent, ...(kind === "season" ? { season: newSeasons[0] } : {}) }, memory: { ...after, notifiedDay: today } };
}

const nextMidnight = (t: number) => { const d = new Date(t); return new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1).getTime(); };

export function upcoming(show: Show, memory: ShowMemory, now: number, until: number, wanted: Wanted): Planned[] {
  const times = new Set<number>();
  for (const v of show.videos) {
    const t = outAt(v.released);
    if (t != null && t > now && t <= until) { times.add(t); if (nextMidnight(t) <= until) times.add(nextMidnight(t)); }
  }
  const out: Planned[] = [];
  let m = memory;
  for (const at of [...times].sort((a, b) => a - b)) {
    const r = whatsNew(show, m, at, wanted);
    m = r.memory;
    if (r.news) out.push({ at, news: r.news, memory: m });
  }
  return out;
}
