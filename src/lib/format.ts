import type { Video } from "./types";

export function formatTime(seconds: number) {
  if (!Number.isFinite(seconds) || seconds < 0) seconds = 0;
  const s = Math.floor(seconds % 60), m = Math.floor((seconds / 60) % 60), h = Math.floor(seconds / 3600);
  return `${h ? `${h}:` : ""}${h ? String(m).padStart(2, "0") : m}:${String(s).padStart(2, "0")}`;
}

export function formatRemaining(position: number, duration: number) {
  if (!(duration > 0)) return "";
  const total = Math.round(Math.max(0, duration - position) / 60);
  const h = Math.floor(total / 60), m = total % 60;
  return h ? `${h}h ${m}m left` : `${Math.max(1, m)}m left`;
}

export const formatRuntime = (runtime?: string) =>
  runtime?.replace(/(\d+) min/, (_, n) => {
    const minutes = Number(n), h = Math.floor(minutes / 60);
    return h ? `${h} hr ${minutes % 60} min` : `${minutes} min`;
  });

export const episodeCode = (season?: number, episode?: number) => (season == null || episode == null ? "" : `S${season}, E${episode}`);
export const ownEpisodeName = (title?: string) => (title && !/^Episode (?:\d+|#\d+\.\d+)$/.test(title.trim()) ? title : undefined);
export const runtimeSeconds = (runtime?: string) => Number(runtime?.match(/(\d+)\s*min/)?.[1] ?? 0) * 60;

export const EARLY_DAYS = 7;
export const isReleased = (video: Video) => !video.released || new Date(video.released).getTime() <= Date.now();
export const isOpenable = (video: Video) => !video.released || new Date(video.released).getTime() <= Date.now() + EARLY_DAYS * 86_400_000;

export function airLabel(video: Video) {
  const date = formatDate(video.released);
  return isReleased(video) ? date : isOpenable(video) ? `Airs ${date}` : `Coming ${date}`;
}

const dateFmt = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric", timeZone: "UTC" });
export function formatDate(iso?: string) {
  if (!iso) return "";
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : dateFmt.format(d);
}

export const seasonLabel = (season: number) => (season === 0 ? "Specials" : `Season ${season}`);
export const joinFacts = (parts: readonly (string | number | false | null | undefined)[]) => parts.filter(Boolean).join(" · ");
export const kindFacts = (item: { type: string; genres?: string[] }): string[] => [item.type === "movie" ? "Movie" : "Series", ...(item.genres ?? []).slice(0, 2)];

export const shortRuntime = (runtime?: string) =>
  runtime?.replace(/^(\d+)\s*min$/, (_, n) => {
    const minutes = Number(n), h = Math.floor(minutes / 60);
    return h ? `${h}h ${minutes % 60}m` : `${minutes}m`;
  }).replace(/\s*min$/, "m");

export const formatBytes = (b: number) =>
  b >= 0.99995e12 ? `${(b / 1e12).toFixed(1)} TB` : b >= 1e9 ? `${(b / 1e9).toFixed(1)} GB` : b >= 0.5e6 ? `${Math.round(b / 1e6)} MB` : "<1 MB";
