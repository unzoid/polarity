import "./watchStats.css";
import { useQueries } from "@tanstack/react-query";
import { Fragment, memo, useMemo, useRef } from "react";
import { createPortal } from "react-dom";
import { Img } from "../components/Img";
import { Tip } from "../components/ui/Tooltip";
import { api } from "../lib/api";
import { formatBytes } from "../lib/format";
import type { Download } from "../lib/library/downloads";
import { computeWatchStats, formatWatchDuration, HEATMAP_WEEKS, type HeatmapDay, type TopShow, type WatchStats } from "../lib/library/watchStats";
import { keys } from "../lib/net/queryKeys";
import type { LibraryItem, Progress } from "../lib/types";
import { cardArtUrl, useLayer } from "../lib/ui";
import { IconChevronRight, IconClose, IconDownload } from "../phone/icons";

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

function cellTooltip(day: HeatmapDay): string {
  if (day.count === 0) return `${day.label} · No activity`;
  const items = plural(day.count, "item");
  return day.seconds >= 60 ? `${day.label} · ${items} · ${formatWatchDuration(day.seconds)}` : `${day.label} · ${items}`;
}

function weekColumns(heatmap: readonly HeatmapDay[]): HeatmapDay[][] {
  const cols: HeatmapDay[][] = [];
  for (let w = 0; w < HEATMAP_WEEKS; w++) {
    cols.push(heatmap.slice(w * 7, w * 7 + 7));
  }
  return cols;
}

function monthHeaders(cols: readonly HeatmapDay[][]): string[] {
  const labels: string[] = [];
  let lastMonth = "";
  let lastShownCol = -3;
  for (let w = 0; w < cols.length; w++) {
    const col = cols[w];
    const month = col[0]?.monthShort ?? "";
    const changed = month !== "" && month !== lastMonth;
    if (changed && w - lastShownCol >= 2) {
      labels.push(month);
      lastMonth = month;
      lastShownCol = w;
    } else {
      if (changed) lastMonth = month;
      labels.push("");
    }
  }
  return labels;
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

  const cols = useMemo(() => weekColumns(stats.heatmap), [stats.heatmap]);
  const months = useMemo(() => monthHeaders(cols), [cols]);

  if (!open || typeof document === "undefined") return null;

  const { movieSeconds, seriesSeconds, moviePct, seriesPct } = stats.movieVsSeriesSplit;
  const hasSplit = movieSeconds + seriesSeconds > 0;

  const savedNote =
    stats.savedCount === 0
      ? "My List"
      : stats.backlogCount > 0
        ? `${stats.backlogCount.toLocaleString()} in backlog`
        : "All watched";

  const episodesNote =
    stats.showsStarted > 0 ? `across ${plural(stats.showsStarted, "show")}` : "Completed";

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
            <p className="dk-ws-sub">
              {profileName ? `${profileName} · Local viewing summary` : "Local viewing summary"}
            </p>
          </div>
          <Tip content="Close" shortcut="Esc" side="bottom">
            <button type="button" className="dk-ws-close" aria-label="Close" onClick={onClose}>
              <IconClose size={18} stroke={2} />
            </button>
          </Tip>
        </header>

        <div className="dk-ws-scroll">
          {/* Hero metric strip */}
          <section className="dk-ws-metrics" aria-label="Summary metrics">
            <div className="dk-ws-metric">
              <span className="dk-ws-metric-label">Watch Time</span>
              <strong className="dk-ws-metric-value tabular">
                {stats.totalSeconds > 0 ? formatWatchDuration(stats.totalSeconds) : "—"}
              </strong>
              <span className="dk-ws-metric-note tabular">
                {plural(stats.trackedEntries, "entry", "entries")}
              </span>
            </div>
            <div className="dk-ws-metric">
              <span className="dk-ws-metric-label">Movies</span>
              <strong className="dk-ws-metric-value tabular">{stats.moviesCompleted.toLocaleString()}</strong>
              <span className="dk-ws-metric-note">Completed</span>
            </div>
            <div className="dk-ws-metric">
              <span className="dk-ws-metric-label">Episodes</span>
              <strong className="dk-ws-metric-value tabular">{stats.episodesCompleted.toLocaleString()}</strong>
              <span className="dk-ws-metric-note tabular">{episodesNote}</span>
            </div>
            <div className="dk-ws-metric">
              <span className="dk-ws-metric-label">Saved</span>
              <strong className="dk-ws-metric-value tabular">{stats.savedCount.toLocaleString()}</strong>
              <span className="dk-ws-metric-note tabular">{savedNote}</span>
            </div>
          </section>

          {/* 12-week activity heatmap */}
          <section className="dk-ws-section" aria-label="12-week activity">
            <div className="dk-ws-section-head">
              <h3 className="dk-ws-section-title">Activity</h3>
              <span className="dk-ws-section-meta">Last 12 weeks</span>
            </div>
            <div className="dk-ws-heat-card">
              <div className="dk-ws-heat-main">
                <div className="dk-ws-months" aria-hidden>
                  {months.map((label, idx) => (
                    <span key={idx} className="dk-ws-month">{label}</span>
                  ))}
                </div>
                <div className="dk-ws-grid" role="grid" aria-label="12-week daily watch activity">
                  {cols.map((week, wIdx) => (
                    <div key={week[0]?.dateKey ?? wIdx} className="dk-ws-week" role="row">
                      {week.map((day) => {
                        const tip = cellTooltip(day);
                        return (
                          <span
                            key={day.dateKey}
                            className="dk-ws-cell"
                            role="gridcell"
                            data-level={day.level}
                            data-date={day.dateKey}
                            title={tip}
                            aria-label={tip}
                          />
                        );
                      })}
                    </div>
                  ))}
                </div>
                <div className="dk-ws-heat-foot">
                  <span className="dk-ws-legend" aria-hidden>
                    <span>Less</span>
                    {([0, 1, 2, 3, 4] as const).map((lvl) => (
                      <i key={lvl} className="dk-ws-legend-dot" data-level={lvl} />
                    ))}
                    <span>More</span>
                  </span>
                </div>
              </div>
              <div className="dk-ws-heat-aside">
                <div className="dk-ws-aside-stat">
                  <span className="dk-ws-aside-label">Last 30 Days</span>
                  <strong className="dk-ws-aside-value tabular">{plural(stats.activeDaysLast30, "active day")}</strong>
                </div>
                <div className="dk-ws-aside-stat">
                  <span className="dk-ws-aside-label">Weekly Streak</span>
                  <strong className="dk-ws-aside-value tabular">
                    {stats.activeWeeksStreak > 0 ? plural(stats.activeWeeksStreak, "week") : "—"}
                  </strong>
                  {stats.longestWeeksStreak > stats.activeWeeksStreak && (
                    <span className="dk-ws-aside-note tabular">Best: {plural(stats.longestWeeksStreak, "week")}</span>
                  )}
                </div>
                <div className="dk-ws-aside-stat">
                  <span className="dk-ws-aside-label">Day Streak</span>
                  <strong className="dk-ws-aside-value tabular">
                    {stats.currentDayStreak > 0 ? plural(stats.currentDayStreak, "day") : "—"}
                  </strong>
                  {stats.longestDayStreak > stats.currentDayStreak && (
                    <span className="dk-ws-aside-note tabular">Best: {plural(stats.longestDayStreak, "day")}</span>
                  )}
                </div>
              </div>
            </div>
          </section>

          {/* Movie vs Series clean hairline proportion bar */}
          {hasSplit && (
            <section className="dk-ws-section" aria-label="Movies versus series watch time">
              <div className="dk-ws-split">
                <div className="dk-ws-split-labels tabular">
                  <span className="dk-ws-split-side">
                    <i className="dk-ws-split-swatch" data-kind="movies" aria-hidden />
                    <strong>Movies</strong>
                    <span>{moviePct}%</span>
                    {movieSeconds > 0 && <span>({formatWatchDuration(movieSeconds)})</span>}
                  </span>
                  <span className="dk-ws-split-side">
                    {seriesSeconds > 0 && <span>({formatWatchDuration(seriesSeconds)})</span>}
                    <span>{seriesPct}%</span>
                    <strong>Series</strong>
                    <i className="dk-ws-split-swatch" data-kind="series" aria-hidden />
                  </span>
                </div>
                <div className="dk-ws-split-track" aria-hidden>
                  {moviePct > 0 && (
                    <span className="dk-ws-split-bar" data-kind="movies" style={{ width: `${moviePct}%` }} />
                  )}
                  {seriesPct > 0 && (
                    <span className="dk-ws-split-bar" data-kind="series" style={{ width: `${seriesPct}%` }} />
                  )}
                </div>
              </div>
            </section>
          )}

          {/* Top Watched Shows */}
          {stats.topShows.length > 0 && (
            <section className="dk-ws-section" aria-label="Most watched shows">
              <div className="dk-ws-section-head">
                <h3 className="dk-ws-section-title">Most Watched Shows</h3>
                <span className="dk-ws-section-meta tabular">{plural(stats.showsStarted, "show")}</span>
              </div>
              <ul className="dk-ws-shows">
                {stats.topShows.map((show) => {
                  const poster = show.poster ? cardArtUrl(show.poster, "poster") : undefined;
                  return (
                    <li key={show.metaId}>
                      <button
                        type="button"
                        className="dk-ws-show"
                        onClick={() => onOpenShow(show)}
                      >
                        <span className="dk-ws-show-poster" aria-hidden>
                          {poster ? (
                            <Img src={poster} alt="" loading="lazy" decoding="async" />
                          ) : (
                            show.name.trim().charAt(0).toUpperCase() || "?"
                          )}
                        </span>
                        <span className="dk-ws-show-info">
                          <span className="dk-ws-show-name">{show.name}</span>
                          <span className="dk-ws-show-meta tabular">{showSubtitle(show)}</span>
                        </span>
                        <IconChevronRight size={15} className="dk-ws-show-chev" />
                      </button>
                    </li>
                  );
                })}
              </ul>
            </section>
          )}

          {/* Offline storage footprint */}
          {stats.downloadedCount > 0 && (
            <div className="dk-ws-offline tabular">
              <IconDownload size={15} />
              <span>
                <strong>Offline library</strong> · {plural(stats.downloadedCount, "title")} ready
                {stats.downloadedBytes > 0 ? ` · ${formatBytes(stats.downloadedBytes)}` : ""}
              </span>
            </div>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
});
