import { usePrefs } from "../settings/prefs";
import type { AnimeCard, AnimeTitle, FuzzyDate, MediaFormat, MediaSeason, MediaStatus, RelationType } from "./anilist";

export const isAnimePreview = (id: string) => id.startsWith("anilist:");
export const isMature = (a: { genres?: string[] | null }) => !!a.genres?.includes("Ecchi");
export const pickTitle = (t: AnimeTitle, lang: "romaji" | "english" | "native") =>
  (lang === "english" ? (t.english ?? t.romaji ?? t.native) : lang === "native" ? (t.native ?? t.romaji ?? t.english) : (t.romaji ?? t.english ?? t.native)) ?? "";

export function heroSubtitle(t: AnimeTitle, lang: "romaji" | "english" | "native", logo: boolean): string | undefined {
  const name = pickTitle(t, lang);
  if (logo) return name || undefined;
  const other = lang === "native" ? (t.romaji ?? t.english) : t.native;
  return other && other !== name ? other : undefined;
}

export const useAnimeTitle = () => { const { animeTitles } = usePrefs(); return (t: AnimeTitle) => pickTitle(t, animeTitles); };
export const useAnimeScore = () => { const { animeScoreFormat } = usePrefs(); return (n?: number | null) => formatScore(n, animeScoreFormat); };

export const FORMAT_LABEL: Record<MediaFormat, string> = {
  TV: "TV", TV_SHORT: "TV Short", MOVIE: "Movie", SPECIAL: "Special", OVA: "OVA",
  ONA: "ONA", MUSIC: "Music", MANGA: "Manga", NOVEL: "Light Novel", ONE_SHOT: "One Shot",
};
export const STATUS_LABEL: Record<MediaStatus, string> = {
  FINISHED: "Finished", RELEASING: "Airing", NOT_YET_RELEASED: "Not Yet Aired", CANCELLED: "Cancelled", HIATUS: "On Hiatus",
};
export const SEASON_LABEL: Record<MediaSeason, string> = { WINTER: "Winter", SPRING: "Spring", SUMMER: "Summer", FALL: "Fall" };
export const RELATION_LABEL: Record<RelationType, string> = {
  PREQUEL: "Prequel", SEQUEL: "Sequel", PARENT: "Main Story", SIDE_STORY: "Side Story", SPIN_OFF: "Spin-off",
  ALTERNATIVE: "Alternative", SUMMARY: "Recap", ADAPTATION: "Adaptation", SOURCE: "Source",
  CHARACTER: "Shares Characters", COMPILATION: "Compilation", CONTAINS: "Contains", OTHER: "Related",
};
export const SOURCE_LABEL: Record<string, string> = {
  ORIGINAL: "Original", MANGA: "Manga", LIGHT_NOVEL: "Light Novel", VISUAL_NOVEL: "Visual Novel", VIDEO_GAME: "Video Game",
  NOVEL: "Novel", WEB_NOVEL: "Web Novel", WEB_MANGA: "Web Manga", ONE_SHOT: "One Shot", DOUJINSHI: "Doujinshi",
  ANIME: "Anime", LIVE_ACTION: "Live Action", GAME: "Game", COMIC: "Comic", MULTIMEDIA_PROJECT: "Multimedia Project",
  PICTURE_BOOK: "Picture Book", OTHER: "Other",
};

export function countdown(seconds: number) {
  if (seconds <= 0) return "now";
  const [d, h, m] = [Math.floor(seconds / 86400), Math.floor((seconds % 86400) / 3600), Math.floor((seconds % 3600) / 60)];
  return d ? `${d}d ${h}h` : h ? `${h}h ${m}m` : `${Math.max(1, m)}m`;
}

export const untilAiring = (airingAt: number) => airingAt - Math.floor(Date.now() / 1000);
export const fuzzyDate = (d?: FuzzyDate | null) =>
  !d?.year ? undefined : d.month ? new Date(d.year, d.month - 1, d.day ?? 1).toLocaleDateString(undefined, { month: "short", day: d.day ? "numeric" : undefined, year: "numeric" }) : String(d.year);

export function comesOut(a: Pick<AnimeCard, "status" | "startDate" | "season" | "seasonYear" | "nextAiringEpisode">): string | undefined {
  if (a.status !== "NOT_YET_RELEASED") return undefined;
  const first = a.nextAiringEpisode ? new Date(a.nextAiringEpisode.airingAt * 1000) : undefined;
  const when = first
    ? fuzzyDate({ year: first.getFullYear(), month: first.getMonth() + 1, day: first.getDate() })
    : a.startDate?.month || !a.season ? fuzzyDate(a.startDate) : a.seasonYear && `${SEASON_LABEL[a.season]} ${a.seasonYear}`;
  return when ? `Comes out ${when}` : "Not out yet";
}

const HTML_CLEANERS: [RegExp, string][] = [
  [/<br\s*\/?>/gi, "\n"], [/<\/?(i|b|em|strong|a)[^>]*>/gi, ""], [/<[^>]+>/g, ""],
  [/&quot;/g, '"'], [/&#039;|&apos;/g, "'"], [/&amp;/g, "&"], [/&mdash;/g, "—"],
  [/\(Source:[^)]*\)/gi, ""], [/\[Written by MAL Rewrite\]/gi, ""], [/Note:.*$/is, ""],
];

export const cleanDescription = (html?: string | null) =>
  html ? HTML_CLEANERS.reduce((s, [re, rep]) => s.replace(re, rep), html).split(/\n\s*\n|\n/).map((p) => p.trim()).filter(Boolean) : [];

export const cardFacts = (a: AnimeCard) =>
  [a.format && FORMAT_LABEL[a.format], a.seasonYear ?? a.startDate?.year, a.format === "MOVIE" ? (a.duration ? `${a.duration} min` : undefined) : a.episodes ? `${a.episodes} eps` : undefined].filter(Boolean).join(" · ");

export const formatScore = (n: number | null | undefined, format: "ten" | "percent") =>
  !n ? undefined : format === "percent" ? `${n}%` : (n / 10).toFixed(1);
