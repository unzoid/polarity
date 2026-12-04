import type { AnimeItem, MetaPreview } from "../types";

const WEEKDAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"] as const;

export function animeItemName(item: Pick<AnimeItem, "name" | "titles">, pref: "romaji" | "english" | "native"): string {
  const { english, romaji, native } = item.titles ?? {};
  return (pref === "native" ? (native || romaji || english) : pref === "romaji" ? (romaji || english || native) : (english || romaji || native)) || item.name;
}

export const formatAnimeItemScore = (score: number | undefined, format: "ten" | "percent"): string | undefined =>
  score == null || !Number.isFinite(score) || score <= 0 ? undefined : format === "percent" ? `${Math.round(score * 10)}%` : score.toFixed(1);

export const animeItemToPreview = (item: AnimeItem, titlePref: "romaji" | "english" | "native" = "english"): MetaPreview => ({
  id: item.id, type: item.type, name: animeItemName(item, titlePref), poster: item.poster, background: item.background,
  logo: item.logo, logos: item.logos, description: item.description,
  releaseInfo: item.year ? String(item.year) : undefined,
  imdbRating: item.score != null && item.score > 0 ? item.score.toFixed(1) : undefined,
  genres: item.genres, certification: item.certification,
});

export const todayWeekday = (date = new Date()): string => WEEKDAYS[date.getDay()];

export function withoutAnimeItems(results: MetaPreview[] | undefined, anime: readonly AnimeItem[] | undefined): MetaPreview[] | undefined {
  if (!results || !anime?.length) return results;
  const ids = new Set(anime.map((a) => a.id));
  return results.filter((m) => !ids.has(m.id));
}
