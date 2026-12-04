import type { AnimeCard } from "./anilist";
import type { Progress } from "../types";

export interface FranchisePart { card: AnimeCard; label: string }
export interface FranchiseSummary { years?: string; parts?: string; status: string; airing?: { label: string; episode: number; airingAt: number } }

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
const ONGOING = new Set(["RELEASING", "NOT_YET_RELEASED", "HIATUS"]);

export function franchiseSummary(parts: FranchisePart[]): FranchiseSummary {
  const years = parts.map((p) => p.card.startDate?.year ?? p.card.seasonYear).filter((y): y is number => y != null);
  const ongoing = parts.some((p) => p.card.status && ONGOING.has(p.card.status));
  const [first, last] = years.length ? [Math.min(...years), Math.max(...years)] : [undefined, undefined];
  const span = first === undefined ? undefined : ongoing ? `${first} to now` : first === last ? String(first) : `${first} to ${last}`;
  const series = parts.filter((p) => p.card.format !== "MOVIE");
  const films = parts.length - series.length;
  const episodes = series.reduce((n, p) => n + (p.card.episodes ?? (p.card.nextAiringEpisode ? p.card.nextAiringEpisode.episode - 1 : 0)), 0);
  const partsText = [series.length && plural(series.length, "season", "seasons"), films && plural(films, "film", "films"), episodes && plural(episodes, "episode", "episodes")].filter(Boolean).join(", ") || undefined;
  const [releasing, coming, paused] = (["RELEASING", "NOT_YET_RELEASED", "HIATUS"] as const).map((s) => parts.find((p) => p.card.status === s));
  const status = releasing ? `${releasing.label} releasing` : coming ? `${coming.label} coming` : paused ? `${paused.label} on hiatus` : "Finished";
  const scheduled = [releasing, coming].find((p) => p?.card.nextAiringEpisode);
  const next = scheduled?.card.nextAiringEpisode;
  return { years: span, parts: partsText, status, airing: scheduled && next ? { label: scheduled.label, episode: next.episode, airingAt: next.airingAt } : undefined };
}

export function continuePart(
  parts: FranchisePart[],
  progress: Progress[],
  entryOf: (videoId: string) => number | undefined,
  linked: (anilistId: number) => string | null | undefined,
): AnimeCard | undefined {
  for (const p of [...progress].sort((a, b) => b.updatedAt - a.updatedAt)) {
    const film = parts.find((x) => x.card.format === "MOVIE" && linked(x.card.id) === p.videoId);
    if (film) return film.card;
    const id = entryOf(p.videoId);
    const part = id !== undefined ? parts.find((x) => x.card.id === id) : undefined;
    if (part) return part.card;
  }
  return undefined;
}
