import "./watchStats.css";
import { useQueries } from "@tanstack/react-query";
import { Fragment, memo, useMemo, useRef, useState, type CSSProperties, type PointerEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Img } from "../components/Img";
import { Tip } from "../components/ui/Tooltip";
import { api } from "../lib/api";
import { formatBytes } from "../lib/format";
import type { Download } from "../lib/library/downloads";
import {
  computeWatchStats, formatWatchDuration, type Daypart, type MovieHabits, type MovieRun, type ShowHabits, type TopShow,
  type WaitingItem, type WatchRhythm, type WatchStats,
} from "../lib/library/watchStats";
import { keys } from "../lib/net/queryKeys";
import { createStore } from "../lib/store";
import type { ContentType, LibraryItem, Progress } from "../lib/types";
import { cardArtUrl, useLayer } from "../lib/ui";
import { IconChevronRight, IconClose, IconDownload } from "../phone/icons";

const watchStatsOpenStore = createStore(false);
export const isWatchStatsOpen = () => watchStatsOpenStore.get();
export const openWatchStats = () => watchStatsOpenStore.set(true);
export const closeWatchStats = () => {
  if (watchStatsOpenStore.get()) watchStatsOpenStore.set(false);
};
export const useWatchStatsOpen = watchStatsOpenStore.use;

function plural(n: number, singular: string, pluralWord = `${singular}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? singular : pluralWord}`;
}

function InsightsGlyph() {
  return (
    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden focusable={false}>
      <path d="M5 19v-5.5" />
      <path d="M12 19V6.5" />
      <path d="M19 19v-9.5" />
    </svg>
  );
}

/**
 * Quiet editorial summary strip mounted in My Polarity (`DeskMy`).
 * Renders only when the user has at least one watched or in-progress entry.
 */
export const WatchStatsStrip = memo(function WatchStatsStrip({
  stats,
  titleLevel = false,
  onOpen,
}: {
  stats: WatchStats;
  /** True when series stats only reflect latest-per-title history rather than full per-episode progress. */
  titleLevel?: boolean;
  onOpen: () => void;
}) {
  if (!stats.hasActivity) return null;

  const segments: string[] = [];
  if (titleLevel && stats.showsStarted > 0) {
    if (stats.moviesCompleted > 0) {
      segments.push(`${plural(stats.moviesCompleted + stats.showsStarted, "title")} watched`);
      segments.push(plural(stats.moviesCompleted, "movie"));
      segments.push(plural(stats.showsStarted, "show"));
    } else {
      segments.push(
        stats.episodesCompleted > 0
          ? `${plural(stats.showsStarted, "show")} watched`
          : `${plural(stats.showsStarted, "show")} in progress`,
      );
    }
  } else {
    if (stats.totalSeconds > 0) segments.push(`${formatWatchDuration(stats.totalSeconds)} watched`);
    if (stats.moviesCompleted > 0) segments.push(plural(stats.moviesCompleted, "movie"));
    if (stats.episodesCompleted > 0) segments.push(plural(stats.episodesCompleted, "episode"));
    if (segments.length === 0) {
      segments.push(`${plural(stats.trackedEntries, "title")} in progress`);
    }
  }

  return (
    <button type="button" className="dk-ws-strip" onClick={onOpen} aria-haspopup="dialog">
      <span className="dk-ws-strip-icon" aria-hidden>
        <InsightsGlyph />
      </span>
      <span className="dk-ws-strip-body tabular">
        {segments.map((part, i) => (
          <Fragment key={part}>
            {i > 0 && <span className="dk-ws-strip-sep" aria-hidden>·</span>}
            <span className={i === 0 ? "dk-ws-strip-lead" : undefined}>{part}</span>
          </Fragment>
        ))}
      </span>
      <span className="dk-ws-strip-cta">
        <span>View Insights</span>
        <IconChevronRight size={16} />
      </span>
    </button>
  );
});

/** What a row or poster in Watch Insights opens. */
export interface InsightsTitle { id: string; type: ContentType; name: string; poster?: string; background?: string }

const DAY = 86_400_000;
const WEEKDAY = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
/** Monday first, so the weekend sits together at the bottom. */
const ROWS = [1, 2, 3, 4, 5, 6, 0];
const DAYPART: Record<Daypart, { when: string; hours: number[] }> = {
  late: { when: "after 9pm", hours: [21, 22, 23, 0, 1, 2, 3, 4] },
  evening: { when: "between 5 and 9pm", hours: [17, 18, 19, 20] },
  afternoon: { when: "between noon and 5pm", hours: [12, 13, 14, 15, 16] },
  morning: { when: "between 5am and noon", hours: [5, 6, 7, 8, 9, 10, 11] },
};

const dayFmt = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });
const dayYearFmt = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric" });
const weekdayDayFmt = new Intl.DateTimeFormat("en-US", { weekday: "short", month: "short", day: "numeric" });
const monthFmt = new Intl.DateTimeFormat("en-US", { month: "long" });
const monthYearFmt = new Intl.DateTimeFormat("en-US", { month: "long", year: "numeric" });

const sameYear = (ms: number) => new Date(ms).getFullYear() === new Date().getFullYear();
const dateLabel = (ms: number) => (sameYear(ms) ? dayFmt : dayYearFmt).format(ms);
/** "in August" for anything over two months back, "on Nov 12" for more recent. */
const addedLabel = (ms: number) => (Date.now() - ms > 60 * DAY ? `in ${(sameYear(ms) ? monthFmt : monthYearFmt).format(ms)}` : `on ${dateLabel(ms)}`);
const hourLabel = (h: number) => (h % 24 === 0 ? "12am" : h === 12 ? "12pm" : h < 12 ? `${h}am` : `${h - 12}pm`);

function waitedLabel(addedAt: number): string {
  if (!addedAt) return "";
  const days = Math.floor((Date.now() - addedAt) / DAY);
  if (days < 1) return "Today";
  if (days < 14) return plural(days, "day");
  if (days < 61) return plural(Math.floor(days / 7), "week");
  if (days < 365) return plural(Math.floor(days / 30.4), "month");
  return plural(Math.floor(days / 365), "year");
}

interface Finding { headline?: string; detail?: string }

function rhythmFinding(r: WatchRhythm): (Finding & { band: Daypart }) | null {
  if (r.totalSeconds < 30 * 60) return null;
  const [band, share] = (Object.entries(r.dayparts) as [Daypart, number][]).sort((a, b) => b[1] - a[1])[0];
  const day = r.topWeekday != null && r.activeDays >= 5 && r.topWeekdayShare >= 0.25 ? `${WEEKDAY[r.topWeekday]} has more watch time than any other day` : undefined;
  return { band, headline: `${Math.round(share * 100)}% of your watching is ${DAYPART[band].when}`, detail: day };
}

function showsFinding(h: ShowHabits): Finding {
  const run = h.longestRun && h.longestRun.episodes >= 3 ? h.longestRun : undefined;
  const runText = run ? `You watched ${run.episodes} episodes of ${run.name} on ${weekdayDayFmt.format(run.at)}, the most of any show in one day` : undefined;
  if (h.started < 3) return { headline: runText };
  return { headline: `${h.keptGoing} of the ${h.started} shows you started went past the first episode`, detail: runText };
}

function moviesFinding(m: MovieHabits): Finding | null {
  const total = m.movies.length;
  if (total < 2) return null;
  const stop = formatWatchDuration(m.medianStopSeconds);
  const parts = [
    m.stopped === 1 && `1 stopped partway, at ${stop}`,
    m.stopped > 1 && `${m.stopped} stopped partway, at a median of ${stop}`,
    m.watching > 0 && `${m.watching} still in progress`,
  ].filter(Boolean);
  return { headline: `You finished ${m.finished} of ${total} movies`, detail: parts.join(" · ") || undefined };
}

function listFinding(waiting: readonly WaitingItem[], savedCount: number): Finding | null {
  if (savedCount === 0) return null;
  if (waiting.length === 0) return { headline: "You've started every title on My List" };
  const oldest = waiting[0];
  return {
    headline: waiting.length === savedCount
      ? `You haven't started ${savedCount === 1 ? "the title" : `any of the ${savedCount} titles`} on My List`
      : `You haven't started ${waiting.length} of the ${savedCount} titles on My List`,
    detail: oldest.addedAt && Date.now() - oldest.addedAt >= 14 * DAY ? `The oldest, ${oldest.name}, was added ${addedLabel(oldest.addedAt)}` : undefined,
  };
}

/** Index of the hovered `[data-index]` child, for charts that read out what's under the pointer. */
function useHoverIndex() {
  const [hover, setHover] = useState<number | null>(null);
  const bind = {
    onPointerOver: (e: PointerEvent) => {
      const i = Number((e.target as HTMLElement).closest<HTMLElement>("[data-index]")?.dataset.index);
      setHover(Number.isInteger(i) ? i : null);
    },
    onPointerLeave: () => setHover(null),
  };
  return [hover, bind] as const;
}

function Section({ label, meta, finding, children }: { label: string; meta?: ReactNode; finding?: Finding | null; children?: ReactNode }) {
  return (
    <section className="dk-ws-section" aria-label={label}>
      <div className="dk-ws-label">
        <h3>{label}</h3>
        {meta && <span className="dk-ws-readout tabular">{meta}</span>}
      </div>
      {finding?.headline && <p className="dk-ws-headline">{finding.headline}</p>}
      {finding?.detail && <p className="dk-ws-detail">{finding.detail}</p>}
      {children}
    </section>
  );
}

function Hero({ stats }: { stats: WatchStats }) {
  const [hover, bind] = useHoverIndex();
  const { weeks, averageWeekSeconds: avg } = stats;
  const last = weeks.length - 1;
  const top = Math.max(avg, ...weeks.map((w) => w.seconds)) || 1;
  const hovered = hover == null ? undefined : weeks[hover];
  const thisWeek = weeks[last]?.seconds ?? 0;
  const readout = hovered
    ? `${hover === last ? "Last 7 days" : hovered.label} · ${hovered.seconds > 0 ? formatWatchDuration(hovered.seconds) : "Nothing watched"}`
    : `${thisWeek > 0 ? `${formatWatchDuration(thisWeek)} in the last 7 days` : "Nothing in the last 7 days"}${avg > 0 ? ` · average ${formatWatchDuration(avg)}` : ""}`;
  return (
    <section className="dk-ws-hero" aria-label="Summary">
      <strong className="dk-ws-total tabular">
        {stats.totalSeconds > 0 ? formatWatchDuration(stats.totalSeconds) : plural(stats.trackedEntries, "title")}
      </strong>
      <p className="dk-ws-pace">
        {stats.totalSeconds > 0 ? "watched" : "started"}
        {stats.firstWatchedAt > 0 ? <> since {dateLabel(stats.firstWatchedAt)}</> : " on this device"}
        {avg > 0 && <>, about <b>{formatWatchDuration(avg)}</b> a week</>}
      </p>
      <div className="dk-ws-trend">
        <div className="dk-ws-label">
          <h3>Last 12 weeks</h3>
          <span className="dk-ws-readout tabular">{readout}</span>
        </div>
        <div className="dk-ws-weeks" role="img" aria-label={`Watch time per week for the last 12 weeks. ${readout}.`} {...bind}>
          {weeks.map((w, i) => (
            <span
              key={w.startKey}
              className="dk-ws-week"
              data-index={i}
              data-on={w.seconds > 0 || undefined}
              data-current={i === last || undefined}
              data-hover={hover === i || undefined}
              style={{ "--h": w.seconds > 0 ? `${Math.max(4, (w.seconds / top) * 100)}%` : "0%" } as CSSProperties}
            >
              <i />
            </span>
          ))}
          {avg > 0 && <span className="dk-ws-avg" style={{ bottom: `${(avg / top) * 100}%` }} aria-hidden />}
        </div>
        <div className="dk-ws-axis" aria-hidden>
          <span>{weeks[0]?.label}</span>
          <span>Last 7 days</span>
        </div>
      </div>
    </section>
  );
}

function RhythmChart({ rhythm, band, onHover }: { rhythm: WatchRhythm; band: Daypart; onHover: (text: string | null) => void }) {
  const max = Math.max(...rhythm.grid.flat()) || 1;
  const inBand = new Set(DAYPART[band].hours);
  const [hover, bind] = useHoverIndex();
  return (
    <div
      className="dk-ws-rhythm"
      role="img"
      aria-label="Time watched by weekday and hour"
      onPointerOver={(e) => {
        bind.onPointerOver(e);
        const i = Number((e.target as HTMLElement).closest<HTMLElement>("[data-index]")?.dataset.index);
        if (!Number.isInteger(i)) return onHover(null);
        const d = Math.floor(i / 24), h = i % 24, v = rhythm.grid[d][h];
        onHover(`${WEEKDAY[d]}s, ${hourLabel(h)}–${hourLabel(h + 1)} · ${v >= 60 ? formatWatchDuration(v) : "Nothing"}`);
      }}
      onPointerLeave={() => { bind.onPointerLeave(); onHover(null); }}
    >
      {ROWS.map((d) => (
        <Fragment key={d}>
          <span className="dk-ws-rhythm-day">{WEEKDAY[d].slice(0, 3)}</span>
          {rhythm.grid[d].map((v, h) => {
            const i = d * 24 + h;
            return (
              <span
                key={h}
                className="dk-ws-rc"
                data-index={i}
                data-band={inBand.has(h) || undefined}
                data-on={v >= 60 || undefined}
                data-hover={hover === i || undefined}
                style={v >= 60 ? ({ "--s": Math.max(0.2, Math.sqrt(v / max)).toFixed(3) } as CSSProperties) : undefined}
              >
                <i />
              </span>
            );
          })}
        </Fragment>
      ))}
      <span />
      {[0, 6, 12, 18].map((h) => (
        <span key={h} className="dk-ws-rhythm-hour" style={{ gridColumn: `${h + 2} / span 6` }}>{hourLabel(h)}</span>
      ))}
    </div>
  );
}

function showLine(show: TopShow): string {
  const at = show.lastSeason != null && show.lastEpisode != null ? `S${show.lastSeason} E${show.lastEpisode}` : "";
  const count = plural(Math.max(1, show.episodesWatched), "episode");
  return at ? `${at} · ${count}` : count;
}

/** Each movie as a bead on its runtime: where it was left, so the habit shows at a glance. */
function StopStrip({ movies, onHover }: { movies: readonly MovieRun[]; onHover: (text: string | null) => void }) {
  const [hover, bind] = useHoverIndex();
  const placed = useMemo(() => {
    const rows: number[] = [];
    return movies
      .slice(0, 40)
      .map((m) => ({ m, x: m.state === "finished" ? 1 : Math.min(1, Math.max(0, m.fraction)) }))
      .sort((a, b) => a.x - b.x)
      .map((p) => {
        let row = rows.findIndex((lastX) => p.x - lastX >= 0.024);
        if (row < 0) row = rows.length < 4 ? rows.length : rows.indexOf(Math.min(...rows));
        rows[row] = p.x;
        return { ...p, row };
      });
  }, [movies]);
  const rowCount = Math.max(1, ...placed.map((p) => p.row + 1));
  const states = new Set(placed.map((p) => p.m.state));
  const text = (m: MovieRun) =>
    m.state === "finished" ? `${m.name} · finished`
    : `${m.name} · ${m.state === "watching" ? "at" : "stopped at"} ${formatWatchDuration(m.position)}${m.duration > 1 ? ` of ${formatWatchDuration(m.duration)}` : ""}`;
  return (
    <>
      <div
        className="dk-ws-stops"
        role="img"
        aria-label="Where each movie was left, from start to end"
        style={{ "--rows": rowCount } as CSSProperties}
        onPointerOver={(e) => {
          bind.onPointerOver(e);
          const i = Number((e.target as HTMLElement).closest<HTMLElement>("[data-index]")?.dataset.index);
          onHover(Number.isInteger(i) ? text(placed[i].m) : null);
        }}
        onPointerLeave={() => { bind.onPointerLeave(); onHover(null); }}
      >
        {placed.map((p, i) => (
          <span
            key={p.m.metaId}
            className="dk-ws-stop"
            data-index={i}
            data-state={p.m.state}
            data-hover={hover === i || undefined}
            style={{ "--x": p.x, "--row": p.row } as CSSProperties}
          />
        ))}
      </div>
      <div className="dk-ws-axis" aria-hidden>
        <span>Start</span>
        <span>Halfway</span>
        <span>End</span>
      </div>
      <div className="dk-ws-legend" aria-hidden>
        {(["finished", "stopped", "watching"] as const).filter((s) => states.has(s)).map((s) => (
          <span key={s}><i data-state={s} />{s === "finished" ? "Finished" : s === "stopped" ? "Stopped" : "In progress"}</span>
        ))}
      </div>
    </>
  );
}

function timeShare(seconds: number, pct: number, both: boolean): string {
  return both ? `${formatWatchDuration(seconds)} · ${pct}% of your time` : formatWatchDuration(seconds);
}

/**
 * Expanded local Watch Insights modal for My Polarity: the total and its pace, then what the history says
 * (when you watch, how you watch shows and movies, what's waiting), each finding with the chart or titles behind it.
 * Dismisses on Escape and scrim click via `useLayer`.
 */
export const WatchStatsSheet = memo(function WatchStatsSheet({
  open,
  stats: statsProp,
  history,
  watching,
  saved,
  downloads,
  watchedThreshold,
  profileName,
  onClose,
  onOpenTitle,
}: {
  open: boolean;
  stats?: WatchStats;
  history?: readonly Progress[];
  watching?: readonly Progress[];
  saved?: readonly LibraryItem[];
  downloads?: readonly Download[];
  watchedThreshold?: number;
  profileName?: string | null;
  onClose: () => void;
  onOpenTitle: (title: InsightsTitle) => void;
}) {
  const layerRef = useRef<HTMLDivElement>(null);
  useLayer(layerRef, open, onClose, { modal: true });
  const [rhythmHover, setRhythmHover] = useState<string | null>(null);
  const [movieHover, setMovieHover] = useState<string | null>(null);

  const seriesIds = useMemo(() => {
    if (!open || (history === undefined && watching === undefined)) return [] as string[];
    const ids = new Set<string>();
    for (const p of history ?? []) if (p.type === "series" && p.metaId) ids.add(p.metaId);
    for (const p of watching ?? []) if (p.type === "series" && p.metaId) ids.add(p.metaId);
    return [...ids];
  }, [open, history, watching]);

  const episodeQueries = useQueries({
    queries: seriesIds.map((metaId) => ({
      queryKey: keys.progress(metaId),
      queryFn: () => api.progressFor(metaId).then((rows) => (Array.isArray(rows) ? rows : [])),
      staleTime: 30_000,
      enabled: open,
    })),
  });

  const episodeStamp = episodeQueries
    .map((q) => (Array.isArray(q.data) ? `${q.dataUpdatedAt}:${q.data.length}` : "-"))
    .join("|");

  const stats = useMemo(() => {
    if (history === undefined && watching === undefined && statsProp) return statsProp;
    const combinedHistory: Progress[] = [...(history ?? [])];
    for (let i = 0; i < episodeQueries.length; i++) {
      const rows = episodeQueries[i]?.data;
      if (Array.isArray(rows) && rows.length > 0) {
        for (let j = 0; j < rows.length; j++) combinedHistory.push(rows[j]);
      }
    }
    return computeWatchStats({
      history: combinedHistory,
      watching,
      saved,
      downloads,
      watchedThreshold,
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [statsProp, history, watching, saved, downloads, watchedThreshold, episodeStamp]);

  if (!open || typeof document === "undefined") return null;

  const rhythm = rhythmFinding(stats.rhythm);
  const { movieSeconds, seriesSeconds, moviePct, seriesPct } = stats.movieVsSeriesSplit;
  const both = movieSeconds > 0 && seriesSeconds > 0;
  const movies = moviesFinding(stats.movieHabits);
  const list = listFinding(stats.waiting, stats.savedCount);
  const topShows = stats.topShows.slice(0, 5);
  const topSeconds = topShows[0]?.seconds || 1;

  return createPortal(
    <div
      ref={layerRef}
      className="dk-ws-layer"
      role="dialog"
      aria-modal="true"
      aria-labelledby="dk-ws-heading"
      tabIndex={-1}
    >
      <div className="dk-ws-scrim" onClick={onClose} aria-hidden />
      <div className="dk-ws-dialog">
        <header className="dk-ws-head">
          <div className="dk-ws-titles">
            <h2 id="dk-ws-heading" className="dk-ws-title">Watch Insights</h2>
            <p className="dk-ws-sub">{profileName ? `${profileName} · On this device` : "On this device"}</p>
          </div>
          <Tip content="Close" shortcut="Esc" side="bottom">
            <button type="button" className="dk-ws-close" aria-label="Close" onClick={onClose}>
              <IconClose size={18} stroke={2} />
            </button>
          </Tip>
        </header>

        <div className="dk-ws-scroll">
          <Hero stats={stats} />

          {rhythm && (
            <Section label="When you watch" meta={rhythmHover ?? "All time, by hour"} finding={rhythm}>
              <RhythmChart rhythm={stats.rhythm} band={rhythm.band} onHover={setRhythmHover} />
            </Section>
          )}

          {topShows.length > 0 && (
            <Section label="Shows" meta={timeShare(seriesSeconds, seriesPct, both)} finding={showsFinding(stats.showHabits)}>
              <ol className="dk-ws-shows">
                {topShows.map((show) => {
                  const poster = show.poster ? cardArtUrl(show.poster, "poster") : undefined;
                  return (
                    <li key={show.metaId}>
                      <button
                        type="button"
                        className="dk-ws-show"
                        onClick={() => onOpenTitle({ id: show.metaId, type: "series", name: show.name, poster: show.poster, background: show.background })}
                      >
                        <span className="dk-ws-show-poster" aria-hidden>
                          {poster ? <Img src={poster} alt="" loading="lazy" decoding="async" /> : show.name.trim().charAt(0).toUpperCase() || "?"}
                        </span>
                        <span className="dk-ws-show-text">
                          <span className="dk-ws-show-name">{show.name}</span>
                          <span className="dk-ws-show-meta tabular">{showLine(show)}</span>
                          <span className="dk-ws-show-share" aria-hidden><i style={{ width: `${Math.max(2, (show.seconds / topSeconds) * 100)}%` }} /></span>
                        </span>
                        <span className="dk-ws-show-time tabular">{show.seconds >= 60 ? formatWatchDuration(show.seconds) : "—"}</span>
                      </button>
                    </li>
                  );
                })}
              </ol>
            </Section>
          )}

          {movies && (
            <Section label="Movies" meta={movieHover ?? timeShare(movieSeconds, moviePct, both)} finding={movies}>
              <StopStrip movies={stats.movieHabits.movies} onHover={setMovieHover} />
            </Section>
          )}

          {list && (
            <Section label="My List" meta={plural(stats.savedCount, "title")} finding={list}>
              {stats.waiting.length > 0 && (
                <ul className="dk-ws-waiting">
                  {stats.waiting.slice(0, 6).map((item) => {
                    const poster = item.poster ? cardArtUrl(item.poster, "poster") : undefined;
                    const waited = waitedLabel(item.addedAt);
                    return (
                      <li key={item.id}>
                        <Tip content={item.name}>
                          <button
                            type="button"
                            className="dk-ws-wait"
                            aria-label={waited ? `${item.name}, on My List for ${waited}` : item.name}
                            onClick={() => onOpenTitle({ id: item.id, type: item.type, name: item.name, poster: item.poster })}
                          >
                            <span className="dk-ws-wait-art" aria-hidden>
                              {poster ? <Img src={poster} alt="" loading="lazy" decoding="async" /> : item.name.trim().charAt(0).toUpperCase() || "?"}
                            </span>
                            {waited && <span className="dk-ws-wait-age tabular" aria-hidden>{waited}</span>}
                          </button>
                        </Tip>
                      </li>
                    );
                  })}
                </ul>
              )}
            </Section>
          )}

          {stats.downloadedCount > 0 && (
            <p className="dk-ws-offline tabular">
              <IconDownload size={15} />
              <span>
                Offline library · {plural(stats.downloadedCount, "title")} ready
                {stats.downloadedBytes > 0 ? ` · ${formatBytes(stats.downloadedBytes)}` : ""}
              </span>
            </p>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
});
