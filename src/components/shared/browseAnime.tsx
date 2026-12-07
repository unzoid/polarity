import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ANIME_GENRES, ANIME_TAGS, FORMAT_LABEL, SEASON_LABEL, STATUS_LABEL,
  animeItemName, animeItemToPreview, formatAnimeItemScore, nextSeason, seasonOf, untilAiring,
  useAnimeBrowseCatalog, useAnimeHomeCatalog, useAnimeSchedule, useAnimeToday, useShelfVisible,
  type AnimeShelfId, type BrowseFilters, type MediaFormat, type MediaSeason, type MediaStatus,
} from "../../lib/anime";
import { useMatureContent } from "../../lib/catalog";
import { metaQuery } from "../../lib/net";
import { useNavigation, type Route } from "../../lib/router";
import { usePrefs } from "../../lib/settings";
import type { AnimeItem } from "../../lib/types";
import { useCardIntent } from "../../lib/ui";
import { menuPoint, openCardMenu } from "../CardMenu";
import { Warning } from "../icons";
import { dedupeById } from "./browseSearch";

export type AnimeCardShape = "poster" | "landscape";

export const HERO_COUNT = 6;
export const ANIME_SORTS: { id: BrowseFilters["sort"]; value: BrowseFilters["sort"]; label: string }[] = [
  { id: "POPULARITY_DESC", value: "POPULARITY_DESC", label: "Popularity" },
  { id: "TRENDING_DESC", value: "TRENDING_DESC", label: "Trending" },
  { id: "SCORE_DESC", value: "SCORE_DESC", label: "Score" },
  { id: "START_DATE_DESC", value: "START_DATE_DESC", label: "Newest" },
  { id: "TITLE_ROMAJI", value: "TITLE_ROMAJI", label: "Title" },
];
export const ANIME_FORMATS: MediaFormat[] = ["TV", "MOVIE", "ONA", "OVA", "SPECIAL", "TV_SHORT"];
export const ANIME_STATUSES: MediaStatus[] = ["RELEASING", "FINISHED", "NOT_YET_RELEASED"];
export const ANIME_SEASONS: MediaSeason[] = ["WINTER", "SPRING", "SUMMER", "FALL"];
export const WEEKDAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"] as const;
export const ANIME_NO_FILTERS = { genre: "", tag: "", season: "", year: 0, format: "", status: "" } as const;

export function shortCountdown(seconds: number) {
  if (seconds <= 0) return "now";
  const d = Math.floor(seconds / 86400);
  if (d > 0) return `${d}d`;
  const h = Math.floor(seconds / 3600);
  return h > 0 ? `${h}h` : `${Math.max(1, Math.floor(seconds / 60))}m`;
}

export function animeItemFacts(item: AnimeItem): string {
  const fmt = item.format && FORMAT_LABEL[item.format as MediaFormat];
  const eps = item.format === "MOVIE" ? (item.duration ? `${item.duration} min` : undefined) : item.episodes ? `${item.episodes} ep` : undefined;
  return [item.year, fmt, eps].filter(Boolean).join(" · ");
}

export function upcomingLabel(item: AnimeItem) {
  if (item.startDate) {
    const parsed = new Date(`${item.startDate}T12:00:00Z`);
    if (!Number.isNaN(parsed.getTime())) return parsed.toLocaleDateString(undefined, { month: "short", day: "numeric" });
  }
  return item.format ? FORMAT_LABEL[item.format as MediaFormat] : undefined;
}

export function airingTimeLabel(item: AnimeItem) {
  if (!item.airing) return item.seasonLabel ?? "Today";
  const time = new Date(item.airing.airingAt * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  return item.seasonLabel ? `${item.seasonLabel} · ${time}` : time;
}

export function animeScheduleSlotMeta(item: AnimeItem) {
  const left = item.airing ? untilAiring(item.airing.airingAt) : 0;
  const aired = item.airing ? left <= 0 : false;
  const time = item.airing ? new Date(item.airing.airingAt * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" }) : "TBA";
  const sub = [item.seasonLabel, item.episodes ? `${item.episodes} Episodes` : undefined, item.format && item.format !== "TV" ? FORMAT_LABEL[item.format as MediaFormat] : undefined].filter(Boolean).join(" · ") || "TV";
  return { left, aired, time, sub };
}

export function useScheduleSlot(item: AnimeItem) {
  const { animeTitles } = usePrefs();
  const open = useOpenAnimeItem(item);
  return { title: animeItemName(item, animeTitles), open, ...animeScheduleSlotMeta(item) };
}

export function AnimeMatureCover({ size = 22 }: { size?: number }) {
  return <span className="card-mature" title="Mature content" aria-label="Mature content"><Warning size={size} /><span className="card-mature-label">18+</span></span>;
}

export function useOpenAnimeItem(item: AnimeItem) {
  const { navigate } = useNavigation(), { animeTitles } = usePrefs(), qc = useQueryClient();
  const preview = useMemo(() => animeItemToPreview(item, animeTitles), [item, animeTitles]);
  const openPage = useCallback(() => navigate({ name: "detail", type: item.type, id: item.id, preview, season: item.seasonHint }), [navigate, item.type, item.id, preview, item.seasonHint]);
  const intent = useCardIntent(() => void qc.prefetchQuery(metaQuery(item.type, item.id)), 150);
  const onContextMenu = useCallback((e: React.MouseEvent<HTMLElement>) => { e.preventDefault(); openCardMenu(preview, menuPoint(e), openPage); }, [preview, openPage]);
  return { onClick: openPage, onContextMenu, preview, ...intent };
}

export function useAnimeCardData(item: AnimeItem, shape: AnimeCardShape = "poster") {
  const prefs = usePrefs(), matureContent = useMatureContent(), { preview, ...open } = useOpenAnimeItem(item);
  const [art, ...artFallbacks] = (shape === "landscape" ? [item.background, item.poster] : [item.poster, item.background]).filter((u, i, all): u is string => !!u && all.indexOf(u) === i);
  return {
    prefs, name: animeItemName(item, prefs.animeTitles),
    score: prefs.animeCardScores ? formatAnimeItemScore(item.score, prefs.animeScoreFormat) : undefined,
    airing: prefs.animeCardCountdown ? item.airing : undefined,
    preview, open, art, artFallbacks, hidden: matureContent === "hide" && !!item.mature, blur: matureContent === "blur" && !!item.mature,
  };
}

export function animeFilterOptions(years: readonly number[]) {
  return {
    genre: ANIME_GENRES.map((g) => ({ id: g, value: g, label: g })),
    tag: ANIME_TAGS.map((t) => ({ id: t, value: t, label: t })),
    year: years.map((y) => ({ id: y, value: String(y), label: String(y) })),
    season: ANIME_SEASONS.map((s) => ({ id: s, value: s, label: SEASON_LABEL[s] })),
    format: ANIME_FORMATS.map((f) => ({ id: f, value: f, label: FORMAT_LABEL[f] })),
    status: ANIME_STATUSES.map((s) => ({ id: s, value: s, label: STATUS_LABEL[s] })),
  };
}

export interface AnimeShelfSpec { id: AnimeShelfId; title: string; shape: AnimeCardShape; items?: AnimeItem[]; label?: (a: AnimeItem) => string | undefined; to: Route }

const SHELF_ORDER: Record<"desk" | "other", [AnimeShelfId, AnimeCardShape][]> = {
  desk: [["season", "landscape"], ["trending", "poster"], ["top", "landscape"], ["upcoming", "poster"], ["movies", "landscape"], ["popular", "poster"]],
  other: [["season", "poster"], ["trending", "poster"], ["upcoming", "poster"], ["top", "landscape"], ["popular", "poster"], ["movies", "landscape"]],
};

export function useAnimeHub(layout: "desk" | "classic" | "tv") {
  const catalog = useAnimeHomeCatalog(), { data } = catalog, visible = useShelfVisible();
  const hasHero = layout !== "tv" && visible("hero"), today = useAnimeToday(visible("today"));
  const heroSlides = useMemo(() => {
    if (!hasHero || !data) return [] as AnimeItem[];
    const pool = dedupeById([...(data.trending ?? []), ...(data.season ?? [])]);
    const withArt = pool.filter((i) => i.background).slice(0, HERO_COUNT);
    return withArt.length ? withArt : pool.slice(0, HERO_COUNT);
  }, [hasHero, data]);
  const featuredIds = useMemo(() => new Set(heroSlides.map((s) => s.id)), [heroSlides]);

  const shelves = useMemo<AnimeShelfSpec[]>(() => {
    const now = seasonOf(), next = nextSeason(now);
    const browse = (title: string, filters: Partial<BrowseFilters>): Route => ({ name: "anime-browse", title, ...filters });
    const seasonTitle = `Airing This ${SEASON_LABEL[now.season]}`, upcomingTitle = `Coming in ${SEASON_LABEL[next.season]} ${next.year}`;
    const defs: Record<string, Omit<AnimeShelfSpec, "id" | "shape">> = {
      season: { title: seasonTitle, items: data?.season, to: browse(seasonTitle, { ...now, sort: "POPULARITY_DESC" }) },
      trending: { title: "Trending Now", items: layout === "tv" ? data?.trending : data?.trending?.filter((a) => !featuredIds.has(a.id)), to: browse("Trending Now", { sort: "TRENDING_DESC" }) },
      top: { title: "Highest Rated", items: data?.top, to: browse("Highest Rated", { sort: "SCORE_DESC" }) },
      upcoming: { title: upcomingTitle, items: data?.upcoming, label: upcomingLabel, to: browse(upcomingTitle, { ...next, sort: "POPULARITY_DESC" }) },
      movies: { title: layout === "desk" ? "Anime Movies" : "Movies", items: data?.movies, to: browse("Anime Movies", { format: "MOVIE", sort: "POPULARITY_DESC" }) },
      popular: { title: "Most Popular", items: data?.popular, to: browse("Most Popular", { sort: "POPULARITY_DESC" }) },
    };
    return SHELF_ORDER[layout === "desk" ? "desk" : "other"].map(([id, shape]) => ({ id, shape, ...defs[id] }));
  }, [layout, data, featuredIds]);

  const on = shelves.filter((s) => visible(s.id));
  return { ...catalog, visible, hasHero, heroSlides, featuredIds, today, shelves, on, showToday: visible("today") && !today.isError && (layout === "tv" || today.data?.length !== 0), showGenres: visible("genres"), todayAt: Math.min(2, on.length) };
}

export function useAnimeBrowseState(from: Partial<BrowseFilters>, debounceMs = 260) {
  const [text, setText] = useState("");
  const [f, setF] = useState<BrowseFilters>(() => {
    const definedFrom = Object.fromEntries(Object.entries(from).filter(([, v]) => v !== undefined)) as Partial<BrowseFilters>;
    return { ...ANIME_NO_FILTERS, search: "", sort: "POPULARITY_DESC", ...definedFrom };
  });
  useEffect(() => {
    const t = window.setTimeout(() => setF((cur) => (cur.search === text.trim() ? cur : { ...cur, search: text.trim() })), debounceMs);
    return () => window.clearTimeout(t);
  }, [text, debounceMs]);
  const set = (patch: Partial<BrowseFilters>) => setF((cur) => ({ ...cur, ...patch }));
  const q = useAnimeBrowseCatalog(f);
  const items = useMemo(() => dedupeById(q.data?.pages.flatMap((p) => p.items) ?? []), [q.data]);
  const thisYear = new Date().getFullYear();
  const years = useMemo(() => Array.from({ length: thisYear + 2 - 1970 }, (_, i) => thisYear + 1 - i), [thisYear]);
  const activeFilters = useMemo(() => {
    const entries: [string, string, Partial<BrowseFilters>][] = [
      ["genre", f.genre, { genre: "" }], ["tag", f.tag, { tag: "" }], ["year", f.year ? String(f.year) : "", { year: 0 }],
      ["season", f.season ? SEASON_LABEL[f.season] : "", { season: "" }], ["format", f.format ? FORMAT_LABEL[f.format] : "", { format: "" }], ["status", f.status ? STATUS_LABEL[f.status] : "", { status: "" }],
    ];
    return entries.filter(([, label]) => !!label).map(([key, label, clear]) => ({ key, label, clear }));
  }, [f.genre, f.tag, f.year, f.season, f.format, f.status]);
  return { text, setText, f, set, q, items, years, activeFilters };
}

export function useAnimeScheduleState() {
  const days = useMemo(() => {
    const today = new Date();
    today.setHours(0, 0, 0, 0);
    return Array.from({ length: 7 }, (_, i) => {
      const date = new Date(today);
      date.setDate(date.getDate() + i);
      return {
        date, weekday: WEEKDAYS[date.getDay()],
        dayName: i === 0 ? "Today" : i === 1 ? "Tomorrow" : date.toLocaleDateString(undefined, { weekday: "short" }),
        dateLabel: date.toLocaleDateString(undefined, { month: "short", day: "numeric" }),
      };
    });
  }, []);
  const [dayIdx, setDayIdx] = useState(0), active = days[dayIdx];
  return { days, dayIdx, setDayIdx, active, ...useAnimeSchedule(active.weekday) };
}
