import type { Download } from "./downloads";
import type { LibraryItem, Progress } from "../types";

export const HEATMAP_WEEKS = 12;
export const HEATMAP_DAYS = HEATMAP_WEEKS * 7; // 84 days
const DEFAULT_WATCHED_THRESHOLD = 0.92;
/** Cap any single video entry at 24h so corrupted durations cannot blow up totals. */
const MAX_ENTRY_SECONDS = 24 * 3600;

export type HeatmapLevel = 0 | 1 | 2 | 3 | 4;

export interface HeatmapDay {
  /** Local calendar date key (`YYYY-MM-DD`). */
  dateKey: string;
  /** Human-readable date label for tooltips (e.g. "Dec 5"). */
  label: string;
  /** Local day of week (0 = Sun .. 6 = Sat). */
  weekday: number;
  /** Short month label (e.g. "Dec") for column headers. */
  monthShort: string;
  /** Day of month (1..31). */
  dayOfMonth: number;
  /** Number of tracked entries updated on this local calendar day. */
  count: number;
  /** Watched seconds attributed to this local calendar day. */
  seconds: number;
  /** Quiet visual intensity tier `0 | 1 | 2 | 3 | 4`. */
  level: HeatmapLevel;
}

export interface TopShow {
  metaId: string;
  name: string;
  poster?: string;
  background?: string;
  /** Completed episodes count for this show. */
  episodes: number;
  /** Total watched seconds across episodes of this show. */
  seconds: number;
}

export interface MovieSeriesSplit {
  movieSeconds: number;
  seriesSeconds: number;
  moviePct: number;
  seriesPct: number;
}

export interface WatchStats {
  /** True when the user has at least one watched or in-progress entry. */
  hasActivity: boolean;
  /** Total deduplicated watched/in-progress entries. */
  trackedEntries: number;
  /** Total watched seconds across completed & in-progress entries, capped per entry. */
  totalSeconds: number;
  moviesCompleted: number;
  episodesCompleted: number;
  showsStarted: number;
  savedCount: number;
  /** Saved items not yet completed in watch history. */
  backlogCount: number;
  /** Saved items that have been completed (or have ≥1 completed episode). */
  savedCompletedCount: number;
  /** Percentage of saved items completed (0..100). */
  savedCompletionPct: number;
  downloadedCount: number;
  downloadedBytes: number;
  /** 84 local calendar days (12 weeks × 7 days) ending today, oldest first. */
  heatmap: HeatmapDay[];
  /** Distinct active local days in the last 30 days (including today). */
  activeDaysLast30: number;
  /** Consecutive active 7-day rolling weeks ending with the current 7-day window. */
  activeWeeksStreak: number;
  /** Longest consecutive run of active 7-day rolling weeks across all dated history. */
  longestWeeksStreak: number;
  /** Consecutive active local calendar days ending today (or yesterday). */
  currentDayStreak: number;
  /** Longest consecutive run of active local calendar days across all dated history. */
  longestDayStreak: number;
  /** Top 6 series ranked by completed episodes, then total watch time. */
  topShows: TopShow[];
  movieVsSeriesSplit: MovieSeriesSplit;
}

export interface WatchStatsInput {
  history?: readonly Progress[];
  saved?: readonly LibraryItem[];
  watching?: readonly Progress[];
  downloads?: readonly Download[];
  /** Completion threshold in `0..1` (defaults to `0.92`). */
  watchedThreshold?: number;
  /** Reference epoch ms for local-day calculations (defaults to `Date.now()`). */
  now?: number;
}

const dayLabelFmt = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });
const monthShortFmt = new Intl.DateTimeFormat("en-US", { month: "short" });

function localDateKeyFromParts(year: number, monthIndex: number, day: number): string {
  const m = monthIndex + 1;
  return `${year}-${m < 10 ? `0${m}` : m}-${day < 10 ? `0${day}` : day}`;
}

function localDateKey(date: Date): string {
  return localDateKeyFromParts(date.getFullYear(), date.getMonth(), date.getDate());
}

/** Integer day number for a local calendar date (DST-safe via UTC noon). */
function localDayNumber(date: Date): number {
  return Math.floor(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / 86_400_000);
}

function safePositive(n: number | undefined): number {
  return typeof n === "number" && Number.isFinite(n) && n > 0 ? n : 0;
}

function entryKey(p: Progress): string {
  if (p.videoId) return p.videoId;
  return `${p.metaId}:${p.season ?? ""}:${p.episode ?? ""}`;
}

function mergeProgressEntries(
  history: readonly Progress[],
  watching: readonly Progress[],
): Progress[] {
  const map = new Map<string, Progress>();
  const ingest = (list: readonly Progress[]) => {
    for (let i = 0; i < list.length; i++) {
      const p = list[i];
      if (!p || !p.metaId) continue;
      const key = entryKey(p);
      const prev = map.get(key);
      if (!prev) {
        map.set(key, p);
        continue;
      }
      const prevAt = safePositive(prev.updatedAt);
      const nextAt = safePositive(p.updatedAt);
      const prevPos = safePositive(prev.position);
      const nextPos = safePositive(p.position);
      const preferNext = nextAt > prevAt || (nextAt === prevAt && nextPos > prevPos);
      const primary = preferNext ? p : prev;
      const secondary = preferNext ? prev : p;
      map.set(key, {
        ...primary,
        name: primary.name || secondary.name,
        poster: primary.poster ?? secondary.poster,
        background: primary.background ?? secondary.background,
      });
    }
  };
  ingest(history);
  ingest(watching);
  return [...map.values()];
}

function computeLevel(count: number, maxCount: number): HeatmapLevel {
  if (count <= 0) return 0;
  if (maxCount <= 4) return Math.min(4, count) as HeatmapLevel;
  return Math.min(4, Math.max(1, Math.ceil((count / maxCount) * 4))) as HeatmapLevel;
}

/**
 * Computes personal watch statistics entirely locally from cached history,
 * in-progress entries, library items, and downloads. Zero network calls.
 */
export function computeWatchStats(input: WatchStatsInput = {}): WatchStats {
  const history = input.history ?? [];
  const saved = input.saved ?? [];
  const watching = input.watching ?? [];
  const downloads = input.downloads ?? [];
  const threshold = Math.min(1, Math.max(0.5, input.watchedThreshold ?? DEFAULT_WATCHED_THRESHOLD));
  const nowMs = typeof input.now === "number" && Number.isFinite(input.now) ? input.now : Date.now();
  const nowDate = new Date(nowMs);
  const todayYear = nowDate.getFullYear();
  const todayMonth = nowDate.getMonth();
  const todayDay = nowDate.getDate();
  const todayNum = localDayNumber(nowDate);

  const merged = mergeProgressEntries(history, watching);

  let totalSeconds = 0;
  let movieSeconds = 0;
  let seriesSeconds = 0;
  let trackedEntries = 0;
  let episodesCompleted = 0;

  const completedMovies = new Set<string>();
  const completedMetaIds = new Set<string>();
  const startedShows = new Set<string>();

  const dayCounts = new Map<string, { count: number; seconds: number }>();
  const activeDayNums = new Set<number>();

  interface ShowAcc {
    metaId: string;
    name: string;
    poster?: string;
    background?: string;
    episodes: number;
    seconds: number;
    lastUpdatedAt: number;
  }
  const shows = new Map<string, ShowAcc>();

  for (let i = 0; i < merged.length; i++) {
    const p = merged[i];
    const pos = safePositive(p.position);
    const dur = safePositive(p.duration);
    const completed = dur > 0 && pos / dur >= threshold;

    // Ignore blank/unstarted placeholder records (e.g. position === 0 and not completed).
    if (!completed && pos <= 0) continue;

    trackedEntries += 1;

    // Exclude unmeasured durations (0, missing, or 1s mark-as-watched sentinel) from watch time.
    const watchedSeconds = dur > 1 ? Math.min(pos, dur, MAX_ENTRY_SECONDS) : 0;
    totalSeconds += watchedSeconds;

    if (p.type === "movie") {
      movieSeconds += watchedSeconds;
      if (completed) {
        completedMovies.add(p.metaId);
        completedMetaIds.add(p.metaId);
      }
    } else if (p.type === "series") {
      seriesSeconds += watchedSeconds;
      startedShows.add(p.metaId);
      if (completed) {
        episodesCompleted += 1;
        completedMetaIds.add(p.metaId);
      }
      const updatedAt = safePositive(p.updatedAt);
      const existing = shows.get(p.metaId);
      if (!existing) {
        shows.set(p.metaId, {
          metaId: p.metaId,
          name: p.name || "Untitled Series",
          poster: p.poster,
          background: p.background,
          episodes: completed ? 1 : 0,
          seconds: watchedSeconds,
          lastUpdatedAt: updatedAt,
        });
      } else {
        existing.episodes += completed ? 1 : 0;
        existing.seconds += watchedSeconds;
        if (updatedAt >= existing.lastUpdatedAt) {
          existing.lastUpdatedAt = updatedAt;
          if (p.name) existing.name = p.name;
          if (p.poster) existing.poster = p.poster;
          if (p.background) existing.background = p.background;
        } else {
          if (!existing.poster && p.poster) existing.poster = p.poster;
          if (!existing.background && p.background) existing.background = p.background;
        }
      }
    }

    // Entries with updatedAt === 0 (e.g. manual mark-as-watched) count in totals, not calendar dates.
    const updatedAt = safePositive(p.updatedAt);
    if (updatedAt > 0) {
      const dt = new Date(updatedAt);
      if (!Number.isNaN(dt.getTime())) {
        const dayNum = localDayNumber(dt);
        if (dayNum <= todayNum) {
          activeDayNums.add(dayNum);
          const key = localDateKey(dt);
          const bucket = dayCounts.get(key);
          if (bucket) {
            bucket.count += 1;
            bucket.seconds += watchedSeconds;
          } else {
            dayCounts.set(key, { count: 1, seconds: watchedSeconds });
          }
        }
      }
    }
  }

  // Build 84-day (12 weeks × 7 days) local-timezone heatmap ending today.
  const rawDays: Omit<HeatmapDay, "level">[] = [];
  let maxDayCount = 0;
  for (let i = 0; i < HEATMAP_DAYS; i++) {
    const offset = HEATMAP_DAYS - 1 - i;
    const dt = new Date(todayYear, todayMonth, todayDay - offset);
    const key = localDateKey(dt);
    const hit = dayCounts.get(key);
    const count = hit?.count ?? 0;
    const seconds = hit?.seconds ?? 0;
    if (count > maxDayCount) maxDayCount = count;
    rawDays.push({
      dateKey: key,
      label: dayLabelFmt.format(dt),
      weekday: dt.getDay(),
      monthShort: monthShortFmt.format(dt),
      dayOfMonth: dt.getDate(),
      count,
      seconds,
    });
  }
  const heatmap: HeatmapDay[] = rawDays.map((d) => ({
    ...d,
    level: computeLevel(d.count, maxDayCount),
  }));

  // Active days in the last 30 local days (offsets 0..29 inclusive).
  let activeDaysLast30 = 0;
  for (const dayNum of activeDayNums) {
    const diff = todayNum - dayNum;
    if (diff >= 0 && diff < 30) activeDaysLast30 += 1;
  }

  // Day streaks (forgiving current streak: active today or yesterday).
  let currentDayStreak = 0;
  let dayCursor = activeDayNums.has(todayNum) ? todayNum : activeDayNums.has(todayNum - 1) ? todayNum - 1 : -1;
  if (dayCursor >= 0) {
    while (activeDayNums.has(dayCursor)) {
      currentDayStreak += 1;
      dayCursor -= 1;
    }
  }

  let longestDayStreak = 0;
  if (activeDayNums.size > 0) {
    const sortedDays = [...activeDayNums].sort((a, b) => a - b);
    let run = 1;
    longestDayStreak = 1;
    for (let i = 1; i < sortedDays.length; i++) {
      if (sortedDays[i] === sortedDays[i - 1] + 1) {
        run += 1;
        if (run > longestDayStreak) longestDayStreak = run;
      } else {
        run = 1;
      }
    }
  }

  // 7-day rolling week streaks aligned with the 12-week grid (bucket 0 = days 0..6 ago).
  const activeWeekBuckets = new Set<number>();
  for (const dayNum of activeDayNums) {
    const diff = todayNum - dayNum;
    if (diff >= 0) activeWeekBuckets.add(Math.floor(diff / 7));
  }

  let activeWeeksStreak = 0;
  while (activeWeekBuckets.has(activeWeeksStreak)) {
    activeWeeksStreak += 1;
  }

  let longestWeeksStreak = 0;
  if (activeWeekBuckets.size > 0) {
    const sortedWeeks = [...activeWeekBuckets].sort((a, b) => a - b);
    let run = 1;
    longestWeeksStreak = 1;
    for (let i = 1; i < sortedWeeks.length; i++) {
      if (sortedWeeks[i] === sortedWeeks[i - 1] + 1) {
        run += 1;
        if (run > longestWeeksStreak) longestWeeksStreak = run;
      } else {
        run = 1;
      }
    }
  }

  // Unique saved items and backlog/completion ratio.
  const uniqueSavedIds = new Set<string>();
  for (let i = 0; i < saved.length; i++) {
    if (saved[i]?.id) uniqueSavedIds.add(saved[i].id);
  }
  const savedCount = uniqueSavedIds.size;
  let savedCompletedCount = 0;
  for (const id of uniqueSavedIds) {
    if (completedMetaIds.has(id)) savedCompletedCount += 1;
  }
  const backlogCount = savedCount - savedCompletedCount;
  const savedCompletionPct = savedCount > 0 ? Math.round((savedCompletedCount / savedCount) * 100) : 0;

  // Offline downloads footprint (completed downloads only).
  let downloadedCount = 0;
  let downloadedBytes = 0;
  for (let i = 0; i < downloads.length; i++) {
    const d = downloads[i];
    if (d && d.state === "done") {
      downloadedCount += 1;
      downloadedBytes += safePositive(d.total ?? d.received);
    }
  }

  // Top 6 shows ranked by completed episodes, then total watch time, then recency, then name.
  const topShows: TopShow[] = [...shows.values()]
    .sort(
      (a, b) =>
        b.episodes - a.episodes ||
        b.seconds - a.seconds ||
        b.lastUpdatedAt - a.lastUpdatedAt ||
        a.name.localeCompare(b.name),
    )
    .slice(0, 6)
    .map(({ metaId, name, poster, background, episodes, seconds }) => ({
      metaId,
      name,
      poster,
      background,
      episodes,
      seconds,
    }));

  // Movie vs Series watch-time split.
  const splitTotal = movieSeconds + seriesSeconds;
  const moviePct = splitTotal > 0 ? Math.round((movieSeconds / splitTotal) * 100) : 0;
  const seriesPct = splitTotal > 0 ? 100 - moviePct : 0;

  return {
    hasActivity: trackedEntries > 0,
    trackedEntries,
    totalSeconds,
    moviesCompleted: completedMovies.size,
    episodesCompleted,
    showsStarted: startedShows.size,
    savedCount,
    backlogCount,
    savedCompletedCount,
    savedCompletionPct,
    downloadedCount,
    downloadedBytes,
    heatmap,
    activeDaysLast30,
    activeWeeksStreak,
    longestWeeksStreak,
    currentDayStreak,
    longestDayStreak,
    topShows,
    movieVsSeriesSplit: {
      movieSeconds,
      seriesSeconds,
      moviePct,
      seriesPct,
    },
  };
}

/** Formats total watch seconds cleanly for editorial display (e.g. "42h 15m", "35m", "<1m"). */
export function formatWatchDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "0m";
  const totalMinutes = Math.round(seconds / 60);
  if (totalMinutes < 1) return "<1m";
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  if (hours === 0) return `${minutes}m`;
  if (minutes === 0) return `${hours.toLocaleString()}h`;
  return `${hours.toLocaleString()}h ${minutes}m`;
}
