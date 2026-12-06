import "./watchStats.css";
import { useQueries } from "@tanstack/react-query";
import { Fragment, memo, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Img } from "../components/Img";
import { Tip } from "../components/ui/Tooltip";
import { api } from "../lib/api";
import { formatBytes } from "../lib/format";
import type { Download } from "../lib/library/downloads";
import { computeWatchStats, formatWatchDuration, type HeatmapDay, type TopShow, type WatchStats } from "../lib/library/watchStats";
import { keys } from "../lib/net/queryKeys";
import { createStore } from "../lib/store";
import type { LibraryItem, Progress } from "../lib/types";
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

function dayReadout(day: HeatmapDay): string {
  if (day.count === 0) return `${day.label} · Nothing watched`;
  const items = plural(day.count, "item");
  return day.seconds >= 60 ? `${day.label} · ${items} · ${formatWatchDuration(day.seconds)}` : `${day.label} · ${items}`;
}

function streakReadout(stats: WatchStats): string {
  const parts = [`${stats.activeDaysLast30} of the last 30 days`];
  if (stats.activeWeeksStreak > 1) parts.push(`${stats.activeWeeksStreak} weeks in a row`);
  if (stats.currentDayStreak > 0) {
    const best = stats.longestDayStreak > stats.currentDayStreak ? `, best ${stats.longestDayStreak}` : "";
    parts.push(`${plural(stats.currentDayStreak, "day")} streak${best}`);
  }
  return parts.join(" · ");
}

/** Bar height as a share of the strip: square-root scaled so one long night doesn't flatten every other day. */
function barHeight(day: HeatmapDay, maxSeconds: number): string {
  if (day.count === 0) return "0%";
  const share = maxSeconds > 0 && day.seconds > 0 ? Math.sqrt(day.seconds / maxSeconds) : day.level / 4;
  return `${Math.max(12, Math.round(share * 100))}%`;
}

/** Month names placed where each month starts, kept clear of the strip's ends so they never collide with "Today". */
function monthMarks(days: readonly HeatmapDay[]): { index: number; label: string }[] {
  const marks: { index: number; label: string }[] = [];
  for (let i = 0; i < days.length; i++) {
    if (days[i].dayOfMonth === 1 && i > 3 && i < days.length - 8) marks.push({ index: i, label: days[i].monthShort });
  }
  return marks;
}

function Lead({ stats }: { stats: WatchStats }) {
  const done = [
    stats.moviesCompleted > 0 && <b key="m">{plural(stats.moviesCompleted, "movie")}</b>,
    stats.episodesCompleted > 0 && <b key="e">{plural(stats.episodesCompleted, "episode")}</b>,
  ].filter(Boolean);
  const { moviePct, seriesPct, movieSeconds, seriesSeconds } = stats.movieVsSeriesSplit;
  return (
    <p className="dk-ws-lead">
      {done.length > 0 ? (
        <>
          {stats.totalSeconds > 0 ? "spent on" : "including"} {done.length === 2 ? <>{done[0]} and {done[1]}</> : done[0]}
          {stats.episodesCompleted > 0 && stats.showsStarted > 0 && <> across <b>{plural(stats.showsStarted, "show")}</b></>}.
        </>
      ) : (
        <>in progress, nothing finished yet.</>
      )}
      {movieSeconds + seriesSeconds > 0 && moviePct > 0 && seriesPct > 0 && (
        <> That&rsquo;s <b>{moviePct}%</b> movies and <b>{seriesPct}%</b> series.</>
      )}
      {stats.savedCount > 0 && (
        <>
          {" "}<b>{stats.savedCount.toLocaleString()}</b> on My List,{" "}
          {stats.backlogCount > 0 ? <><b>{stats.backlogCount.toLocaleString()}</b> not started.</> : <>all watched.</>}
        </>
      )}
    </p>
  );
}

function ActivityStrip({ stats }: { stats: WatchStats }) {
  const [hover, setHover] = useState<number | null>(null);
  const days = stats.heatmap;
  const maxSeconds = useMemo(() => days.reduce((m, d) => Math.max(m, d.seconds), 0), [days]);
  const marks = useMemo(() => monthMarks(days), [days]);
  const hovered = hover == null ? undefined : days[hover];
  return (
    <section className="dk-ws-section" aria-label="Last 12 weeks">
      <div className="dk-ws-section-head">
        <h3 className="dk-ws-section-title">Last 12 weeks</h3>
        <span className="dk-ws-readout tabular">{hovered ? dayReadout(hovered) : streakReadout(stats)}</span>
      </div>
      <div
        className="dk-ws-bars"
        role="img"
        aria-label={`Daily watch time for the last 12 weeks. ${streakReadout(stats)}.`}
        onPointerOver={(e) => {
          const i = Number((e.target as HTMLElement).closest<HTMLElement>("[data-index]")?.dataset.index);
          if (Number.isInteger(i)) setHover(i);
        }}
        onPointerLeave={() => setHover(null)}
      >
        {days.map((day, i) => (
          <span key={day.dateKey} className="dk-ws-cell" data-index={i} data-active={day.count > 0 || undefined} data-hover={hover === i || undefined}>
            <i style={{ height: barHeight(day, maxSeconds) }} />
          </span>
        ))}
      </div>
      <div className="dk-ws-axis" aria-hidden>
        {marks.map((m) => (
          <span key={m.index} style={{ left: `${(m.index / days.length) * 100}%` }}>{m.label}</span>
        ))}
        <span className="dk-ws-axis-today">Today</span>
      </div>
    </section>
  );
}

function showSubtitle(show: TopShow): string {
  const parts: string[] = [];
  if (show.episodes > 0) parts.push(plural(show.episodes, "episode"));
  else parts.push("In progress");
  if (show.seconds > 0) parts.push(formatWatchDuration(show.seconds));
  return parts.join(" · ");
}

/**
 * Expanded local Watch Insights modal for My Polarity.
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
  onOpenShow,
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
  onOpenShow: (show: TopShow) => void;
}) {
  const layerRef = useRef<HTMLDivElement>(null);
  useLayer(layerRef, open, onClose, { modal: true });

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
          <section className="dk-ws-hero" aria-label="Summary">
            <strong className="dk-ws-total tabular">
              {stats.totalSeconds > 0 ? formatWatchDuration(stats.totalSeconds) : plural(stats.trackedEntries, "title")}
            </strong>
            <Lead stats={stats} />
          </section>

          <ActivityStrip stats={stats} />

          {stats.topShows.length > 0 && (
            <section className="dk-ws-section" aria-label="Most watched shows">
              <div className="dk-ws-section-head">
                <h3 className="dk-ws-section-title">Most watched</h3>
                <span className="dk-ws-readout tabular">{plural(stats.showsStarted, "show")} started</span>
              </div>
              <ol className="dk-ws-shows">
                {stats.topShows.map((show, rank) => {
                  const poster = show.poster ? cardArtUrl(show.poster, "poster") : undefined;
                  return (
                    <li key={show.metaId}>
                      <button type="button" className="dk-ws-show" onClick={() => onOpenShow(show)}>
                        <span className="dk-ws-show-rank tabular" aria-hidden>{rank + 1}</span>
                        <span className="dk-ws-show-poster" aria-hidden>
                          {poster ? <Img src={poster} alt="" loading="lazy" decoding="async" /> : show.name.trim().charAt(0).toUpperCase() || "?"}
                        </span>
                        <span className="dk-ws-show-name">{show.name}</span>
                        <span className="dk-ws-show-meta tabular">{showSubtitle(show)}</span>
                      </button>
                    </li>
                  );
                })}
              </ol>
            </section>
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
