import type { Video } from "./types";

const MIN_RE = /(\d+) min/;
const OWN_EPISODE_RE = /^Episode (?:\d+|#\d+\.\d+)$/;
const RUNTIME_MIN_RE = /(\d+)\s*min/;
const SHORT_RUNTIME_RE = /^(\d+)\s*min$/;
const TRAILING_MIN_RE = /\s*min$/;

export function formatTime(seconds: number) {
  if (!Number.isFinite(seconds) || seconds < 0) seconds = 0;
  const s = Math.floor(seconds % 60), m = Math.floor((seconds / 60) % 60), h = Math.floor(seconds / 3600);
  const ss = s < 10 ? `0${s}` : `${s}`;
  return h ? `${h}:${m < 10 ? `0${m}` : m}:${ss}` : `${m}:${ss}`;
}

export function formatRemaining(position: number, duration: number) {
  if (!(duration > 0)) return "";
  const total = Math.round(Math.max(0, duration - position) / 60);
  const h = Math.floor(total / 60), m = total % 60;
  return h ? `${h}h ${m}m left` : `${Math.max(1, m)}m left`;
}

export const formatRuntime = (runtime?: string) =>
  runtime?.replace(MIN_RE, (_, n) => {
    const minutes = Number(n), h = Math.floor(minutes / 60);
    return h ? `${h} hr ${minutes % 60} min` : `${minutes} min`;
  });

export const episodeCode = (season?: number, episode?: number) => (season == null || episode == null ? "" : `S${season}, E${episode}`);
export const ownEpisodeName = (title?: string) => (title && !OWN_EPISODE_RE.test(title.trim()) ? title : undefined);
export const runtimeSeconds = (runtime?: string) => Number(runtime?.match(RUNTIME_MIN_RE)?.[1] ?? 0) * 60;

export const EARLY_DAYS = 7;
export const isReleased = (video: Video) => !video.released || Date.parse(video.released) <= Date.now();
export const isOpenable = (video: Video) => !video.released || Date.parse(video.released) <= Date.now() + EARLY_DAYS * 86_400_000;
export function airLabel(video: Video) {
  const date = formatDate(video.released);
  return isReleased(video) ? date : isOpenable(video) ? `Airs ${date}` : `Coming ${date}`;
}

const dateFmt = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric", timeZone: "UTC" });
const dateFmtCache = new Map<string, string>();
export function formatDate(iso?: string) {
  if (!iso) return "";
  const hit = dateFmtCache.get(iso);
  if (hit !== undefined) return hit;
  const ts = Date.parse(iso);
  const out = Number.isNaN(ts) ? "" : dateFmt.format(ts);
  if (dateFmtCache.size >= 512) dateFmtCache.clear();
  dateFmtCache.set(iso, out);
  return out;
}

export const seasonLabel = (season: number) => (season === 0 ? "Specials" : `Season ${season}`);
export const joinFacts = (parts: readonly (string | number | false | null | undefined)[]) => parts.filter(Boolean).join(" · ");
export const kindFacts = (item: { type: string; genres?: string[] }): string[] => [item.type === "movie" ? "Movie" : "Series", ...(item.genres ?? []).slice(0, 2)];

export const shortRuntime = (runtime?: string) =>
  runtime?.replace(SHORT_RUNTIME_RE, (_, n) => {
    const minutes = Number(n), h = Math.floor(minutes / 60);
    return h ? `${h}h ${minutes % 60}m` : `${minutes}m`;
  }).replace(TRAILING_MIN_RE, "m");

export const formatBytes = (b: number) =>
  b >= 0.99995e12 ? `${(b / 1e12).toFixed(1)} TB` : b >= 1e9 ? `${(b / 1e9).toFixed(1)} GB` : b >= 0.5e6 ? `${Math.round(b / 1e6)} MB` : "<1 MB";
