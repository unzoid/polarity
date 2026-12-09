import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ANIME_GENRES, ANIME_TAGS, animeItemName, animeItemToPreview, formatAnimeItemScore, nextSeason, seasonOf, untilAiring,
  useAnimeBrowseCatalog, useAnimeHomeCatalog, useAnimeSchedule, useAnimeToday, useShelfVisible,
  type AnimeCard, type AnimeShelfId, type BrowseFilters, type FranchisePart, type FranchiseSummary, type FuzzyDate,
  type MediaFormat, type MediaSeason, type MediaStatus, type UpNext,
} from "../../lib/anime";
import { useMatureContent } from "../../lib/catalog";
import { formatTime } from "../../lib/format";
import { getLocale, t, useLocale, useT, type TranslateFn } from "../../lib/i18n";
import { formatDate } from "../../lib/i18n/format";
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
export const ANIME_SORT_IDS: readonly BrowseFilters["sort"][] = [
  "POPULARITY_DESC",
  "TRENDING_DESC",
  "SCORE_DESC",
  "START_DATE_DESC",
  "TITLE_ROMAJI",
];
export const ANIME_FORMATS: MediaFormat[] = ["TV", "MOVIE", "ONA", "OVA", "SPECIAL", "TV_SHORT"];
export const ANIME_STATUSES: MediaStatus[] = ["RELEASING", "FINISHED", "NOT_YET_RELEASED"];
export const ANIME_SEASONS: MediaSeason[] = ["WINTER", "SPRING", "SUMMER", "FALL"];
export const WEEKDAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"] as const;
export const ANIME_NO_FILTERS = { genre: "", tag: "", season: "", year: 0, format: "", status: "" } as const;

const TIME_OPTS: Intl.DateTimeFormatOptions = { hour: "numeric", minute: "2-digit" };
const SHORT_DATE_OPTS: Intl.DateTimeFormatOptions = { month: "short", day: "numeric" };
const WEEKDAY_SHORT_OPTS: Intl.DateTimeFormatOptions = { weekday: "short" };

export function animeFormatLabel(tr: TranslateFn, format: MediaFormat | string | null | undefined): string | undefined {
  switch (format) {
    case "TV": return tr("anime.format.tv");
    case "TV_SHORT": return tr("anime.format.tvShort");
    case "MOVIE": return tr("anime.format.movie");
    case "SPECIAL": return tr("anime.format.special");
    case "OVA": return tr("anime.format.ova");
    case "ONA": return tr("anime.format.ona");
    case "MUSIC": return tr("anime.format.music");
    case "MANGA": return tr("anime.format.manga");
    case "NOVEL": return tr("anime.format.novel");
    case "ONE_SHOT": return tr("anime.format.oneShot");
    default: return undefined;
  }
}

export function animeSeasonLabel(tr: TranslateFn, season: MediaSeason): string {
  switch (season) {
    case "WINTER": return tr("anime.season.winter");
    case "SPRING": return tr("anime.season.spring");
    case "SUMMER": return tr("anime.season.summer");
    case "FALL": return tr("anime.season.fall");
  }
}

export function animeStatusLabel(tr: TranslateFn, status: MediaStatus): string {
  switch (status) {
    case "FINISHED": return tr("anime.status.finished");
    case "RELEASING": return tr("anime.status.releasing");
    case "NOT_YET_RELEASED": return tr("anime.status.notYetReleased");
    case "CANCELLED": return tr("anime.status.cancelled");
    case "HIATUS": return tr("anime.status.hiatus");
  }
}

export function animeSortLabel(tr: TranslateFn, sort: BrowseFilters["sort"]): string {
  switch (sort) {
    case "TRENDING_DESC": return tr("anime.sort.trending");
    case "SCORE_DESC": return tr("anime.sort.score");
    case "START_DATE_DESC": return tr("anime.sort.newest");
    case "TITLE_ROMAJI": return tr("anime.sort.title");
    default: return tr("anime.sort.popularity");
  }
}

export function animeSortOptions(tr: TranslateFn = t): { id: BrowseFilters["sort"]; value: BrowseFilters["sort"]; label: string }[] {
  return ANIME_SORT_IDS.map((id) => ({ id, value: id, label: animeSortLabel(tr, id) }));
}

export function animeGenreLabel(tr: TranslateFn, genre: string): string {
  switch (genre) {
    case "Action": return tr("anime.genre.action");
    case "Adventure": return tr("anime.genre.adventure");
    case "Comedy": return tr("anime.genre.comedy");
    case "Drama": return tr("anime.genre.drama");
    case "Fantasy": return tr("anime.genre.fantasy");
    case "Horror": return tr("anime.genre.horror");
    case "Mahou Shoujo": return tr("anime.genre.mahouShoujo");
    case "Mecha": return tr("anime.genre.mecha");
    case "Music": return tr("anime.genre.music");
    case "Mystery": return tr("anime.genre.mystery");
    case "Psychological": return tr("anime.genre.psychological");
    case "Romance": return tr("anime.genre.romance");
    case "Sci-Fi": return tr("anime.genre.sciFi");
    case "Slice of Life": return tr("anime.genre.sliceOfLife");
    case "Sports": return tr("anime.genre.sports");
    case "Supernatural": return tr("anime.genre.supernatural");
    case "Thriller": return tr("anime.genre.thriller");
    default: return genre;
  }
}

export function animeTagLabel(tr: TranslateFn, tag: string): string {
  switch (tag) {
    case "Isekai": return tr("anime.tag.isekai");
    case "Shounen": return tr("anime.tag.shounen");
    case "Seinen": return tr("anime.tag.seinen");
    case "Shoujo": return tr("anime.tag.shoujo");
    case "Josei": return tr("anime.tag.josei");
    case "Iyashikei": return tr("anime.tag.iyashikei");
    case "Super Power": return tr("anime.tag.superPower");
    case "Martial Arts": return tr("anime.tag.martialArts");
    case "Military": return tr("anime.tag.military");
    case "School": return tr("anime.tag.school");
    case "Reincarnation": return tr("anime.tag.reincarnation");
    case "Time Loop": return tr("anime.tag.timeLoop");
    case "Vampire": return tr("anime.tag.vampire");
    case "Cyberpunk": return tr("anime.tag.cyberpunk");
    case "Historical": return tr("anime.tag.historical");
    case "Survival": return tr("anime.tag.survival");
    case "Idol": return tr("anime.tag.idol");
    default: return tag;
  }
}

export function formatAnimeCountdown(seconds: number, tr: TranslateFn = t): string {
  if (seconds <= 0) return tr("anime.sched.now");
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (days > 0) return tr("anime.countdown.daysHours", { days, hours });
  if (hours > 0) return tr("anime.countdown.hoursMinutes", { hours, minutes });
  return tr("anime.countdown.minutes", { minutes: Math.max(1, minutes) });
}

export function shortCountdown(seconds: number, tr: TranslateFn = t): string {
  if (seconds <= 0) return tr("anime.sched.now");
  const days = Math.floor(seconds / 86400);
  if (days > 0) return tr("anime.countdown.days", { days });
  const hours = Math.floor(seconds / 3600);
  return hours > 0 ? tr("anime.countdown.hours", { hours }) : tr("anime.countdown.minutes", { minutes: Math.max(1, Math.floor(seconds / 60)) });
}

export function formatFuzzyDate(d?: FuzzyDate | null, locale: string = getLocale()): string | undefined {
  if (!d?.year) return undefined;
  if (!d.month) return String(d.year);
  return formatDate(
    new Date(d.year, d.month - 1, d.day ?? 1),
    { month: "short", day: d.day ? "numeric" : undefined, year: "numeric" },
    locale,
  );
}

export function animeComesOutText(
  a: Pick<AnimeCard, "status" | "startDate" | "season" | "seasonYear" | "nextAiringEpisode">,
  tr: TranslateFn = t,
  locale: string = getLocale(),
): string | undefined {
  if (a.status !== "NOT_YET_RELEASED") return undefined;
  const first = a.nextAiringEpisode ? new Date(a.nextAiringEpisode.airingAt * 1000) : undefined;
  const when = first
    ? formatFuzzyDate({ year: first.getFullYear(), month: first.getMonth() + 1, day: first.getDate() }, locale)
    : a.startDate?.month || !a.season
      ? formatFuzzyDate(a.startDate, locale)
      : a.seasonYear
        ? `${animeSeasonLabel(tr, a.season)} ${a.seasonYear}`
        : undefined;
  return when ? tr("anime.episodes.comesOut", { date: when }) : tr("anime.episodes.notOutYet");
}

const FRANCHISE_ONGOING = new Set(["RELEASING", "NOT_YET_RELEASED", "HIATUS"]);

export function animeFranchiseSummary(parts: FranchisePart[], tr: TranslateFn = t): FranchiseSummary {
  const years = parts.map((p) => p.card.startDate?.year ?? p.card.seasonYear).filter((y): y is number => y != null);
  const ongoing = parts.some((p) => p.card.status && FRANCHISE_ONGOING.has(p.card.status));
  const [first, last] = years.length ? [Math.min(...years), Math.max(...years)] : [undefined, undefined];
  const span = first === undefined
    ? undefined
    : ongoing
      ? tr("anime.summary.yearsOngoing", { start: String(first) })
      : first === last
        ? String(first)
        : tr("anime.summary.yearsRange", { start: String(first), end: String(last) });
  const series = parts.filter((p) => p.card.format !== "MOVIE");
  const films = parts.length - series.length;
  const episodes = series.reduce((n, p) => n + (p.card.episodes ?? (p.card.nextAiringEpisode ? p.card.nextAiringEpisode.episode - 1 : 0)), 0);
  const partsText = [
    series.length ? tr("anime.summary.seasons", { count: series.length }) : undefined,
    films ? tr("anime.summary.films", { count: films }) : undefined,
    episodes ? tr("anime.summary.episodes", { count: episodes }) : undefined,
  ].filter(Boolean).join(", ") || undefined;
  const [releasing, coming, paused] = (["RELEASING", "NOT_YET_RELEASED", "HIATUS"] as const).map((s) => parts.find((p) => p.card.status === s));
  const status = releasing
    ? tr("anime.summary.statusReleasing", { label: releasing.label })
    : coming
      ? tr("anime.summary.statusComing", { label: coming.label })
      : paused
        ? tr("anime.summary.statusHiatus", { label: paused.label })
        : tr("anime.status.finished");
  const scheduled = [releasing, coming].find((p) => p?.card.nextAiringEpisode);
  const next = scheduled?.card.nextAiringEpisode;
  return { years: span, parts: partsText, status, airing: scheduled && next ? { label: scheduled.label, episode: next.episode, airingAt: next.airingAt } : undefined };
}

export function animeUpNextLabel(next: UpNext, isMovie: boolean, tr: TranslateFn = t): string {
  if (isMovie) return next.resumeAt ? tr("anime.surface.resumeAt", { time: formatTime(next.resumeAt) }) : tr("detail.play");
  if (!next.ep) return tr("detail.play");
  if (next.kind === "resume") return tr("anime.surface.resumeEpisode", { episode: next.ep.number });
  return next.kind === "start" && next.ep.number === 1
    ? tr("anime.surface.playFirstEpisode")
    : tr("anime.surface.playEpisode", { episode: next.ep.number });
}

export function animeCardFacts(a: AnimeCard, tr: TranslateFn = t): string {
  const fmt = animeFormatLabel(tr, a.format);
  const eps = a.format === "MOVIE"
    ? (a.duration ? tr("media.runtimeMinutes", { minutes: a.duration }) : undefined)
    : a.episodes
      ? tr("anime.episodesAbbr", { count: a.episodes })
      : undefined;
  return [fmt, a.seasonYear ?? a.startDate?.year, eps].filter(Boolean).join(" · ");
}

export function animeItemFacts(item: AnimeItem, tr: TranslateFn = t): string {
  const fmt = animeFormatLabel(tr, item.format);
  const eps = item.format === "MOVIE"
    ? (item.duration ? tr("media.runtimeMinutes", { minutes: item.duration }) : undefined)
    : item.episodes
      ? tr("anime.episodesShort", { count: item.episodes })
      : undefined;
  return [item.year, fmt, eps].filter(Boolean).join(" · ");
}

export function upcomingLabel(item: AnimeItem, tr: TranslateFn = t, locale: string = getLocale()) {
  if (item.startDate) {
    const parsed = new Date(`${item.startDate}T12:00:00Z`);
    if (!Number.isNaN(parsed.getTime())) return formatDate(parsed, SHORT_DATE_OPTS, locale);
  }
  return animeFormatLabel(tr, item.format);
}

export function airingTimeLabel(item: AnimeItem, tr: TranslateFn = t, locale: string = getLocale()) {
  if (!item.airing) return item.seasonLabel ?? tr("anime.sched.today");
  const time = formatDate(item.airing.airingAt * 1000, TIME_OPTS, locale);
  return item.seasonLabel ? `${item.seasonLabel} · ${time}` : time;
}

export function animeScheduleSlotMeta(item: AnimeItem, tr: TranslateFn = t, locale: string = getLocale()) {
  const left = item.airing ? untilAiring(item.airing.airingAt) : 0;
  const aired = item.airing ? left <= 0 : false;
  const time = item.airing ? formatDate(item.airing.airingAt * 1000, TIME_OPTS, locale) : tr("anime.sched.tba");
  const sub = [
    item.seasonLabel,
    item.episodes ? tr("media.episodes", { count: item.episodes }) : undefined,
    item.format && item.format !== "TV" ? animeFormatLabel(tr, item.format) : undefined,
  ].filter(Boolean).join(" · ") || tr("anime.format.tv");
  return { left, aired, time, sub };
}

export function useScheduleSlot(item: AnimeItem) {
  const tr = useT();
  const { locale } = useLocale();
  const { animeTitles } = usePrefs();
  const open = useOpenAnimeItem(item);
  return { title: animeItemName(item, animeTitles), open, ...animeScheduleSlotMeta(item, tr, locale) };
}

export function AnimeMatureCover({ size = 22 }: { size?: number }) {
  const tr = useT();
  const label = tr("anime.matureContent");
  return <span className="card-mature" title={label} aria-label={label}><Warning size={size} /><span className="card-mature-label">18+</span></span>;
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

export function animeFilterOptions(years: readonly number[], tr: TranslateFn = t) {
  return {
    genre: ANIME_GENRES.map((g) => ({ id: g, value: g, label: animeGenreLabel(tr, g) })),
    tag: ANIME_TAGS.map((tag) => ({ id: tag, value: tag, label: animeTagLabel(tr, tag) })),
    year: years.map((y) => ({ id: y, value: String(y), label: String(y) })),
    season: ANIME_SEASONS.map((s) => ({ id: s, value: s, label: animeSeasonLabel(tr, s) })),
    format: ANIME_FORMATS.map((f) => ({ id: f, value: f, label: animeFormatLabel(tr, f) ?? f })),
    status: ANIME_STATUSES.map((s) => ({ id: s, value: s, label: animeStatusLabel(tr, s) })),
  };
}

export interface AnimeShelfSpec { id: AnimeShelfId; title: string; shape: AnimeCardShape; items?: AnimeItem[]; label?: (a: AnimeItem) => string | undefined; to: Route }

const SHELF_ORDER: Record<"desk" | "other", [AnimeShelfId, AnimeCardShape][]> = {
  desk: [["season", "landscape"], ["trending", "poster"], ["top", "landscape"], ["upcoming", "poster"], ["movies", "landscape"], ["popular", "poster"]],
  other: [["season", "poster"], ["trending", "poster"], ["upcoming", "poster"], ["top", "landscape"], ["popular", "poster"], ["movies", "landscape"]],
};

export function useAnimeHub(layout: "desk" | "classic" | "tv") {
  const tr = useT();
  const { locale } = useLocale();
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
    const seasonTitle = tr("anime.shelf.airingSeason", { season: animeSeasonLabel(tr, now.season) });
    const upcomingTitle = tr("anime.shelf.comingSeason", { season: animeSeasonLabel(tr, next.season), year: String(next.year) });
    const trendingTitle = tr("anime.shelf.trendingNow");
    const topTitle = tr("anime.shelf.highestRated");
    const moviesBrowseTitle = tr("anime.movies");
    const popularTitle = tr("anime.shelf.mostPopular");
    const defs: Record<string, Omit<AnimeShelfSpec, "id" | "shape">> = {
      season: { title: seasonTitle, items: data?.season, to: browse(seasonTitle, { ...now, sort: "POPULARITY_DESC" }) },
      trending: { title: trendingTitle, items: layout === "tv" ? data?.trending : data?.trending?.filter((a) => !featuredIds.has(a.id)), to: browse(trendingTitle, { sort: "TRENDING_DESC" }) },
      top: { title: topTitle, items: data?.top, to: browse(topTitle, { sort: "SCORE_DESC" }) },
      upcoming: { title: upcomingTitle, items: data?.upcoming, label: (a) => upcomingLabel(a, tr, locale), to: browse(upcomingTitle, { ...next, sort: "POPULARITY_DESC" }) },
      movies: { title: layout === "desk" ? moviesBrowseTitle : tr("anime.shelf.moviesShort"), items: data?.movies, to: browse(moviesBrowseTitle, { format: "MOVIE", sort: "POPULARITY_DESC" }) },
      popular: { title: popularTitle, items: data?.popular, to: browse(popularTitle, { sort: "POPULARITY_DESC" }) },
    };
    return SHELF_ORDER[layout === "desk" ? "desk" : "other"].map(([id, shape]) => ({ id, shape, ...defs[id] }));
  }, [layout, data, featuredIds, tr, locale]);

  const on = shelves.filter((s) => visible(s.id));
  return { ...catalog, visible, hasHero, heroSlides, featuredIds, today, shelves, on, showToday: visible("today") && !today.isError && (layout === "tv" || today.data?.length !== 0), showGenres: visible("genres"), todayAt: Math.min(2, on.length) };
}

export function useAnimeBrowseState(from: Partial<BrowseFilters>, debounceMs = 260) {
  const tr = useT();
  const [text, setText] = useState("");
  const [f, setF] = useState<BrowseFilters>(() => {
    const definedFrom = Object.fromEntries(Object.entries(from).filter(([, v]) => v !== undefined)) as Partial<BrowseFilters>;
    return { ...ANIME_NO_FILTERS, search: "", sort: "POPULARITY_DESC", ...definedFrom };
  });
  useEffect(() => {
    const timer = window.setTimeout(() => setF((cur) => (cur.search === text.trim() ? cur : { ...cur, search: text.trim() })), debounceMs);
    return () => window.clearTimeout(timer);
  }, [text, debounceMs]);
  const set = (patch: Partial<BrowseFilters>) => setF((cur) => ({ ...cur, ...patch }));
  const q = useAnimeBrowseCatalog(f);
  const items = useMemo(() => dedupeById(q.data?.pages.flatMap((p) => p.items) ?? []), [q.data]);
  const thisYear = new Date().getFullYear();
  const years = useMemo(() => Array.from({ length: thisYear + 2 - 1970 }, (_, i) => thisYear + 1 - i), [thisYear]);
  const activeFilters = useMemo(() => {
    const entries: [string, string, Partial<BrowseFilters>][] = [
      ["genre", f.genre ? animeGenreLabel(tr, f.genre) : "", { genre: "" }],
      ["tag", f.tag ? animeTagLabel(tr, f.tag) : "", { tag: "" }],
      ["year", f.year ? String(f.year) : "", { year: 0 }],
      ["season", f.season ? animeSeasonLabel(tr, f.season) : "", { season: "" }],
      ["format", f.format ? (animeFormatLabel(tr, f.format) ?? f.format) : "", { format: "" }],
      ["status", f.status ? animeStatusLabel(tr, f.status) : "", { status: "" }],
    ];
    return entries.filter(([, label]) => !!label).map(([key, label, clear]) => ({ key, label, clear }));
  }, [f.genre, f.tag, f.year, f.season, f.format, f.status, tr]);
  return { text, setText, f, set, q, items, years, activeFilters };
}

export function useAnimeScheduleState() {
  const tr = useT();
  const { locale } = useLocale();
  const days = useMemo(() => {
    const today = new Date();
    today.setHours(0, 0, 0, 0);
    return Array.from({ length: 7 }, (_, i) => {
      const date = new Date(today);
      date.setDate(date.getDate() + i);
      return {
        date, weekday: WEEKDAYS[date.getDay()],
        dayName: i === 0 ? tr("anime.sched.today") : i === 1 ? tr("anime.sched.tomorrow") : formatDate(date, WEEKDAY_SHORT_OPTS, locale),
        dateLabel: formatDate(date, SHORT_DATE_OPTS, locale),
      };
    });
  }, [tr, locale]);
  const [dayIdx, setDayIdx] = useState(0), active = days[dayIdx];
  return { days, dayIdx, setDayIdx, active, ...useAnimeSchedule(active.weekday) };
}
