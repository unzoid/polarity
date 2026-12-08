import type { Download } from "./downloads";
import type { ContentType, LibraryItem, Progress } from "../types";

export const HEATMAP_WEEKS = 12;
export const HEATMAP_DAYS = HEATMAP_WEEKS * 7; // 84 days
const DEFAULT_WATCHED_THRESHOLD = 0.92;
/** Cap any single video entry at 24h so corrupted durations cannot blow up totals. */
const MAX_ENTRY_SECONDS = 24 * 3600;
/** Less than this and nothing really got watched: opened, checked, closed. */
const PEEK_SECONDS = 60;
/** An unfinished movie touched within this window is still being watched, not given up on. */
const STILL_WATCHING_MS = 14 * 86_400_000;
/** Time watched is laid back from the moment it stopped, at most this far, to find the hours it happened in. */
const SITTING_CAP_SECONDS = 4 * 3600;
/** Nights belong to the day they started: until 5am counts as the evening before. */
const DAY_TURNS_AT_HOUR = 5;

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
  /** Distinct episodes actually watched (finished, or past a peek). */
  episodesWatched: number;
  /** Total watched seconds across episodes of this show. */
  seconds: number;
  /** Season and episode of the most recently watched episode. */
  lastSeason?: number;
  lastEpisode?: number;
  /** Epoch ms of the most recent dated episode, 0 when undated. */
  lastWatchedAt: number;
}

export type Daypart = "morning" | "afternoon" | "evening" | "late";

export interface WatchRhythm {
  /** Seconds watched per local weekday (0 = Sun) and hour (0..23), laid back from each stop over the time watched. */
  grid: number[][];
  totalSeconds: number;
  /** Share (0..1) per part of the day: morning 5–12, afternoon 12–17, evening 17–21, late 21–5. */
  dayparts: Record<Daypart, number>;
  /** Weekday (0 = Sun) with the most time, nights counted to the day they started; null when nothing is dated. */
  topWeekday: number | null;
  topWeekdayShare: number;
  /** Distinct local days with dated watching. */
  activeDays: number;
}

export interface ShowRun {
  metaId: string;
  name: string;
  poster?: string;
  background?: string;
  /** Distinct episodes watched in one day. */
  episodes: number;
  seconds: number;
  /** Local date key of that day. */
  dateKey: string;
  /** Epoch ms of the last episode that day. */
  at: number;
}

export interface ShowHabits {
  /** Shows with at least one episode watched past a peek. */
  started: number;
  /** Of those, shows where a second episode got watched. */
  keptGoing: number;
  /** Most episodes of one show watched in a single day. */
  longestRun?: ShowRun;
}

export interface MovieRun {
  metaId: string;
  name: string;
  poster?: string;
  background?: string;
  position: number;
  duration: number;
  /** 0..1 of the runtime reached. */
  fraction: number;
  /** finished; stopped (unfinished and left alone for two weeks); watching (unfinished, touched lately). */
  state: "finished" | "stopped" | "watching";
  updatedAt: number;
}

export interface MovieHabits {
  finished: number;
  stopped: number;
  watching: number;
  /** Median point the stopped movies were left at, in seconds. */
  medianStopSeconds: number;
  /** Every movie watched past a peek, most recent first. */
  movies: MovieRun[];
}

export interface WaitingItem {
  id: string;
  type: ContentType;
  name: string;
  poster?: string;
  addedAt: number;
}

export interface WeekBucket {
  /** Local date key of the first day of this rolling 7-day window. */
  startKey: string;
  /** "Nov 10–16" or "Nov 28 – Dec 4". */
  label: string;
  seconds: number;
  count: number;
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
  /** Top 6 series ranked by watch time, then completed episodes. */
  topShows: TopShow[];
  movieVsSeriesSplit: MovieSeriesSplit;
  /** The 12 rolling weeks of the heatmap, oldest first; the last one ends today. */
  weeks: WeekBucket[];
  /** Epoch ms of the earliest dated watching, 0 when nothing is dated. */
  firstWatchedAt: number;
  /** Dated watch time spread over every week since the first, 0 until there are two weeks of it. */
  averageWeekSeconds: number;
  rhythm: WatchRhythm;
  showHabits: ShowHabits;
  movieHabits: MovieHabits;
  /** My List titles with nothing watched yet, longest waiting first. */
  waiting: WaitingItem[];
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
    watched: Set<string>;
    seconds: number;
    lastUpdatedAt: number;
    lastSeason?: number;
    lastEpisode?: number;
  }
  const shows = new Map<string, ShowAcc>();
  const startedMetaIds = new Set<string>();
  const movies = new Map<string, MovieRun>();
  const runs = new Map<string, ShowRun & { watched: Set<string> }>();
  const grid = Array.from({ length: 7 }, () => new Array<number>(24).fill(0));
  const nightDays = new Array<number>(7).fill(0);
  let rhythmSeconds = 0;
  let datedSeconds = 0;
  let firstWatchedAt = 0;

  for (let i = 0; i < merged.length; i++) {
    const p = merged[i];
    const pos = safePositive(p.position);
    const dur = safePositive(p.duration);
    const completed = dur > 0 && pos / dur >= threshold;

    // Ignore blank/unstarted placeholder records (e.g. position === 0 and not completed).
    if (!completed && pos <= 0) continue;

    trackedEntries += 1;
    startedMetaIds.add(p.metaId);

    // Exclude unmeasured durations (0, missing, or 1s mark-as-watched sentinel) from watch time.
    const watchedSeconds = dur > 1 ? Math.min(pos, dur, MAX_ENTRY_SECONDS) : 0;
    totalSeconds += watchedSeconds;
    const watchedPastPeek = completed || pos >= PEEK_SECONDS;
    const stamp = safePositive(p.updatedAt);

    if (p.type === "movie") {
      movieSeconds += watchedSeconds;
      if (completed) {
        completedMovies.add(p.metaId);
        completedMetaIds.add(p.metaId);
      }
      const prevRun = movies.get(p.metaId);
      if (watchedPastPeek && (!prevRun || stamp >= prevRun.updatedAt)) {
        const fraction = completed ? 1 : dur > 0 ? Math.min(1, pos / dur) : 0;
        movies.set(p.metaId, {
          metaId: p.metaId,
          name: p.name || prevRun?.name || "Untitled Movie",
          poster: p.poster ?? prevRun?.poster,
          background: p.background ?? prevRun?.background,
          position: Math.min(pos, dur || pos),
          duration: dur,
          fraction,
          state: completed ? "finished" : stamp > 0 && nowMs - stamp < STILL_WATCHING_MS ? "watching" : "stopped",
          updatedAt: stamp,
        });
      }
    } else if (p.type === "series") {
      seriesSeconds += watchedSeconds;
      startedShows.add(p.metaId);
      if (completed) {
        episodesCompleted += 1;
        completedMetaIds.add(p.metaId);
      }
      const updatedAt = stamp;
      const existing = shows.get(p.metaId);
      if (!existing) {
        shows.set(p.metaId, {
          metaId: p.metaId,
          name: p.name || "Untitled Series",
          poster: p.poster,
          background: p.background,
          episodes: completed ? 1 : 0,
          watched: new Set(watchedPastPeek ? [entryKey(p)] : []),
          seconds: watchedSeconds,
          lastUpdatedAt: updatedAt,
          lastSeason: p.season,
          lastEpisode: p.episode,
        });
      } else {
        existing.episodes += completed ? 1 : 0;
        if (watchedPastPeek) existing.watched.add(entryKey(p));
        existing.seconds += watchedSeconds;
        if (updatedAt >= existing.lastUpdatedAt) {
          existing.lastUpdatedAt = updatedAt;
          if (p.season != null) existing.lastSeason = p.season;
          if (p.episode != null) existing.lastEpisode = p.episode;
          if (p.name) existing.name = p.name;
          if (p.poster) existing.poster = p.poster;
          if (p.background) existing.background = p.background;
        } else {
          if (!existing.poster && p.poster) existing.poster = p.poster;
          if (!existing.background && p.background) existing.background = p.background;
        }
      }
      if (watchedPastPeek && stamp > 0) {
        const runKey = `${p.metaId}|${localDateKey(new Date(stamp))}`;
        const run = runs.get(runKey);
        if (!run) {
          runs.set(runKey, {
            metaId: p.metaId, name: p.name || "Untitled Series", poster: p.poster, background: p.background,
            episodes: 1, seconds: watchedSeconds, dateKey: localDateKey(new Date(stamp)), at: stamp, watched: new Set([entryKey(p)]),
          });
        } else if (!run.watched.has(entryKey(p))) {
          run.watched.add(entryKey(p));
          run.episodes += 1;
          run.seconds += watchedSeconds;
          if (stamp > run.at) run.at = stamp;
          run.poster ??= p.poster;
        }
      }
    }

    if (stamp > 0 && watchedSeconds > 0) {
      datedSeconds += watchedSeconds;
      // Lay the time watched back from where it stopped, hour by hour, so a two-hour film ending at 1am fills 11pm to 1am.
      const end = stamp;
      let t = end - Math.min(watchedSeconds, SITTING_CAP_SECONDS) * 1000;
      while (t < end) {
        const at = new Date(t);
        const nextHour = new Date(at.getFullYear(), at.getMonth(), at.getDate(), at.getHours() + 1).getTime();
        const stop = Math.min(end, nextHour > t ? nextHour : t + 3_600_000);
        const secs = (stop - t) / 1000;
        grid[at.getDay()][at.getHours()] += secs;
        const nightDay = at.getHours() < DAY_TURNS_AT_HOUR ? (at.getDay() + 6) % 7 : at.getDay();
        nightDays[nightDay] += secs;
        rhythmSeconds += secs;
        t = stop;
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
          if (firstWatchedAt === 0 || updatedAt < firstWatchedAt) firstWatchedAt = updatedAt;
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

  const weeks: WeekBucket[] = [];
  for (let w = 0; w < HEATMAP_WEEKS; w++) {
    const span = heatmap.slice(w * 7, w * 7 + 7);
    const first = span[0], last = span[span.length - 1];
    weeks.push({
      startKey: first.dateKey,
      label: first.monthShort === last.monthShort ? `${first.label}–${last.dayOfMonth}` : `${first.label} – ${last.label}`,
      seconds: span.reduce((sum, d) => sum + d.seconds, 0),
      count: span.reduce((sum, d) => sum + d.count, 0),
    });
  }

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

  // Top 6 shows ranked by time spent, then completed episodes, then recency, then name.
  const topShows: TopShow[] = [...shows.values()]
    .sort(
      (a, b) =>
        b.seconds - a.seconds ||
        b.episodes - a.episodes ||
        b.lastUpdatedAt - a.lastUpdatedAt ||
        a.name.localeCompare(b.name),
    )
    .slice(0, 6)
    .map(({ metaId, name, poster, background, episodes, watched, seconds, lastSeason, lastEpisode, lastUpdatedAt }) => ({
      metaId,
      name,
      poster,
      background,
      episodes,
      episodesWatched: Math.max(watched.size, episodes),
      seconds,
      lastSeason,
      lastEpisode,
      lastWatchedAt: lastUpdatedAt,
    }));

  // Shows tried vs kept, and the most episodes of one show in a day.
  let showsTried = 0;
  let showsKept = 0;
  for (const show of shows.values()) {
    if (show.watched.size === 0) continue;
    showsTried += 1;
    if (show.watched.size >= 2) showsKept += 1;
  }
  let longestRun: ShowRun | undefined;
  for (const run of runs.values()) {
    if (!longestRun || run.episodes > longestRun.episodes || (run.episodes === longestRun.episodes && run.seconds > longestRun.seconds)) {
      longestRun = { metaId: run.metaId, name: run.name, poster: run.poster, background: run.background, episodes: run.episodes, seconds: run.seconds, dateKey: run.dateKey, at: run.at };
    }
  }

  // Movies: how far each got.
  const movieRuns = [...movies.values()].sort((a, b) => b.updatedAt - a.updatedAt);
  const stoppedAt = movieRuns.filter((m) => m.state === "stopped").map((m) => m.position).sort((a, b) => a - b);
  const mid = stoppedAt.length >> 1;
  const medianStopSeconds = stoppedAt.length === 0 ? 0 : stoppedAt.length % 2 ? stoppedAt[mid] : (stoppedAt[mid - 1] + stoppedAt[mid]) / 2;

  // When: parts of the day and the biggest weekday.
  const share = (hours: number[]) => (rhythmSeconds > 0 ? hours.reduce((sum, h) => sum + grid.reduce((s, row) => s + row[h], 0), 0) / rhythmSeconds : 0);
  const range = (from: number, to: number) => Array.from({ length: to - from }, (_, i) => from + i);
  let topWeekday: number | null = null;
  for (let d = 0; d < 7; d++) if (nightDays[d] > 0 && (topWeekday == null || nightDays[d] > nightDays[topWeekday])) topWeekday = d;
  const rhythm: WatchRhythm = {
    grid,
    totalSeconds: rhythmSeconds,
    dayparts: {
      morning: share(range(5, 12)),
      afternoon: share(range(12, 17)),
      evening: share(range(17, 21)),
      late: share([21, 22, 23, 0, 1, 2, 3, 4]),
    },
    topWeekday,
    topWeekdayShare: topWeekday != null && rhythmSeconds > 0 ? nightDays[topWeekday] / rhythmSeconds : 0,
    activeDays: activeDayNums.size,
  };

  // Pace: dated time over every week since the first dated day.
  const firstDayNum = activeDayNums.size > 0 ? Math.min(...activeDayNums) : todayNum;
  const spanDays = todayNum - firstDayNum + 1;
  const averageWeekSeconds = activeDayNums.size > 0 && spanDays >= 14 ? datedSeconds / Math.ceil(spanDays / 7) : 0;

  // My List titles nothing has been watched of yet, longest waiting first.
  const waitingById = new Map<string, WaitingItem>();
  for (const item of saved) {
    if (!item?.id || startedMetaIds.has(item.id) || waitingById.has(item.id)) continue;
    waitingById.set(item.id, { id: item.id, type: item.type, name: item.name, poster: item.poster, addedAt: safePositive(item.addedAt) });
  }
  const waiting = [...waitingById.values()].sort((a, b) => (a.addedAt || Infinity) - (b.addedAt || Infinity));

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
    weeks,
    firstWatchedAt,
    averageWeekSeconds,
    rhythm,
    showHabits: { started: showsTried, keptGoing: showsKept, longestRun },
    movieHabits: {
      finished: movieRuns.filter((m) => m.state === "finished").length,
      stopped: stoppedAt.length,
      watching: movieRuns.filter((m) => m.state === "watching").length,
      medianStopSeconds,
      movies: movieRuns,
    },
    waiting,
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
