import { useQueries } from "@tanstack/react-query";
import { useDeferredValue, useMemo } from "react";
import { api } from "../api";
import { keys, useContinueWatching, useLibrary, useWatchHistory } from "../net/queries";
import { concurrency } from "../net/limiter";
import type { Meta, Video } from "../types";

const PAST_DAYS = 7;
const FUTURE_DAYS = 90;
const MAX_SHOWS = 60;
const DAY = 86_400_000;
const lookup = concurrency(6);

export interface CalendarEntry { show: Meta; video: Video; day: number }

const midnight = (t: number) => {
  const d = new Date(t);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
};

const shiftDays = (base: number, delta: number) => {
  const d = new Date(base);
  d.setDate(d.getDate() + delta);
  return d.getTime();
};

const nameCollator = new Intl.Collator();
const airDayCache = new Map<string, number>();
const BARE_DATE_RE = /^(\d{4})-(\d{2})-(\d{2})$/;

/** "2024-05-03" (bare local date) or a full timestamp → that calendar day, local time. */
export function airDay(released?: string): number | null {
  if (!released) return null;
  const trimmed = released.trim();
  if (trimmed.length < 10) return null;
  const cached = airDayCache.get(trimmed);
  if (cached !== undefined) return cached;

  let ts: number;
  const bare = BARE_DATE_RE.exec(trimmed);
  if (bare) {
    const y = Number(bare[1]);
    const m = Number(bare[2]);
    const d = Number(bare[3]);
    const dt = new Date(y, m - 1, d);
    if (dt.getFullYear() !== y || dt.getMonth() !== m - 1 || dt.getDate() !== d) return null;
    ts = dt.getTime();
  } else {
    const ms = Date.parse(trimmed);
    if (Number.isNaN(ms)) return null;
    ts = midnight(ms);
  }
  if (airDayCache.size < 2048) airDayCache.set(trimmed, ts);
  return ts;
}

/** Whether a calendar entry has aired as of `now` (exact instant for timestamps, local day for bare dates). */
export function isEntryAired(entry: CalendarEntry, now = Date.now()): boolean {
  const released = entry.video.released?.trim();
  if (released && !BARE_DATE_RE.test(released)) {
    const ms = Date.parse(released);
    if (!Number.isNaN(ms)) return ms <= now;
  }
  return entry.day <= midnight(now);
}

export function useCalendar(enabled = true, all = false) {
  const { data: library } = useLibrary();
  const { data: watching } = useContinueWatching();
  const { data: history } = useWatchHistory();

  const ids = useMemo(() => {
    const seen = new Set<string>();
    const out: string[] = [];
    const add = (id: string, type: string) => {
      if (type === "series" && !seen.has(id)) { seen.add(id); out.push(id); }
    };
    for (const p of watching ?? []) add(p.metaId, p.type);
    for (const l of library ?? []) add(l.id, l.type);
    for (const p of history ?? []) add(p.metaId, p.type);
    return out.slice(0, MAX_SHOWS);
  }, [library, watching, history]);

  const queries = useMemo(
    () =>
      ids.map((id) => ({
        queryKey: keys.meta("series", id),
        queryFn: () => lookup(() => api.meta("series", id)),
        staleTime: 60 * 60_000,
        gcTime: 2 * 60 * 60_000,
        enabled,
      })),
    [ids, enabled],
  );
  const metas = useQueries({ queries });

  const loading = !library || metas.some((q) => q.isLoading);
  const shows: Meta[] = [];
  const stampParts: string[] = [];
  for (let i = 0; i < metas.length; i++) {
    const q = metas[i];
    if (q.data) {
      shows.push(q.data);
      stampParts.push(`${q.data.id}:${q.dataUpdatedAt}:${q.data.videos.length}`);
    }
  }
  // Defer intermediate streaming updates while shows resolve so 60 meta responses coalesce cleanly.
  const rawStamp = stampParts.join(",");
  const deferredStamp = useDeferredValue(rawStamp);
  const stamp = loading ? deferredStamp : rawStamp;

  const entries = useMemo(() => {
    const today = midnight(Date.now());
    const from = all ? -Infinity : shiftDays(today, -PAST_DAYS);
    const to = all ? Infinity : shiftDays(today, FUTURE_DAYS);
    const out: CalendarEntry[] = [];
    for (let i = 0; i < shows.length; i++) {
      const show = shows[i];
      const videos = show.videos;
      for (let j = 0; j < videos.length; j++) {
        const video = videos[j];
        if (video.season === 0) continue;
        const day = airDay(video.released);
        if (day != null && day >= from && day <= to) out.push({ show, video, day });
      }
    }
    return out.sort((a, b) => a.day - b.day || nameCollator.compare(a.show.name, b.show.name) || a.video.episode - b.video.episode);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stamp, all]);

  return { entries, loading, showCount: ids.length };
}

export function byDay(entries: CalendarEntry[]) {
  const days: { day: number; entries: CalendarEntry[] }[] = [];
  for (const e of entries) {
    const last = days[days.length - 1];
    if (last?.day === e.day) last.entries.push(e);
    else days.push({ day: e.day, entries: [e] });
  }
  return days;
}

let cachedFirstWeekday: number | undefined;
function firstWeekday() {
  if (cachedFirstWeekday !== undefined) return cachedFirstWeekday;
  try {
    const locale = new Intl.Locale(navigator.language) as Intl.Locale & {
      getWeekInfo?: () => { firstDay: number };
      weekInfo?: { firstDay: number };
    };
    const first = (locale.getWeekInfo?.() ?? locale.weekInfo)?.firstDay; // 1 = Monday … 7 = Sunday
    cachedFirstWeekday = first ? first % 7 : 1;
  } catch {
    cachedFirstWeekday = 1;
  }
  return cachedFirstWeekday;
}

export function weekStart(t: number, offset = 0, first = firstWeekday()) {
  const d = new Date(t);
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - ((d.getDay() - first + 7) % 7) + offset * 7);
  return d.getTime();
}

export function weekDays(start: number) {
  const d = new Date(start);
  return Array.from({ length: 7 }, (_, i) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + i).getTime());
}

export function monthWeeks(year: number, month: number, first = firstWeekday()) {
  const out: number[] = [];
  const end = new Date(year, month + 1, 1).getTime();
  for (let start = weekStart(new Date(year, month, 1).getTime(), 0, first); start < end; start = weekStart(start, 1, first)) out.push(start);
  return out;
}

const weekday = new Intl.DateTimeFormat(undefined, { weekday: "long" });
const dateFmt = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "long" });

export function dayLabel(day: number) {
  const diff = Math.round((day - midnight(Date.now())) / DAY);
  const name = diff === 0 ? "Today" : diff === 1 ? "Tomorrow" : diff === -1 ? "Yesterday" : weekday.format(day);
  return { name, date: dateFmt.format(day), past: diff < 0, today: diff === 0 };
}
