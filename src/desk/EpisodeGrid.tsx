import { SegmentedControl, SegmentedControlIndicator, SegmentedControlItem } from "@ui-sdk/react/segmented-control";
import { Toggle } from "@ui-sdk/react/toggle";
import { Tooltip, TooltipContent, TooltipTrigger } from "@ui-sdk/react/tooltip";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { cardMenu } from "../components/CardMenu";
import { Img } from "../components/Img";
import { Tip } from "../components/ui/Tooltip";
import type { EpisodeFlags } from "../lib/anime";
import { formatRemaining, isOpenable, isReleased } from "../lib/format";
import { episodeEntry, watchedFraction } from "../lib/library";
import type { EpisodeLayout, Meta, Progress, Video } from "../lib/types";
import { cardArtUrl, sizedArt } from "../lib/ui";
import { useVerticalWindow } from "../lib/ui/windowing";
import { IconCheck, IconPlay } from "../phone/icons";

const tipDateFmt = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", year: "numeric" });
const WINDOW_THRESHOLD = 100;

function colsForDialogWidth(width: number): number {
  if (width <= 0) return 10;
  if (width <= 400) return 5;
  if (width <= 560) return 6;
  if (width <= 760) return 8;
  return 10;
}

interface TilePayload {
  video: Video;
  number: number;
  flag?: EpisodeFlags;
  progress?: Progress;
  watched: boolean;
  inProgress: boolean;
  fraction: number;
  unreleased: boolean;
  isUpNext: boolean;
  fallbackStill?: string;
  runtime?: string;
}

/**
 * Episode layout switcher built on `@ui-sdk/react/segmented-control` with a sliding pill indicator.
 * Shows Side by side (`row`), Listed (`list`), and — for anime over 100 episodes — Compact grid (`grid`).
 */
export const EpisodeLayoutSwitch = memo(function EpisodeLayoutSwitch({
  value,
  allowGrid,
  onChange,
}: {
  value: EpisodeLayout;
  allowGrid: boolean;
  onChange: (next: EpisodeLayout) => void;
}) {
  const effective: EpisodeLayout = value === "grid" && !allowGrid ? "row" : value;
  return (
    <SegmentedControl
      className="dk-eps-radios"
      aria-label="Episode layout"
      value={effective}
      onValueChange={(next) => {
        if (next === "row" || next === "list" || next === "grid") onChange(next);
      }}
    >
      <SegmentedControlIndicator className="dk-eps-seg-ind" />
      <Tip content="Side by side" side="top">
        <SegmentedControlItem value="row" className="dk-eps-seg-btn" aria-label="Side by side">
          <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden>
            <rect x="2" y="5" width="7" height="10" rx="2" fill="currentColor" />
            <rect x="11" y="5" width="7" height="10" rx="2" fill="currentColor" opacity="0.55" />
          </svg>
        </SegmentedControlItem>
      </Tip>
      <Tip content="Listed" side="top">
        <SegmentedControlItem value="list" className="dk-eps-seg-btn" aria-label="Listed">
          <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden>
            <rect x="2" y="3.5" width="16" height="5.5" rx="1.8" fill="currentColor" />
            <rect x="2" y="11" width="16" height="5.5" rx="1.8" fill="currentColor" opacity="0.55" />
          </svg>
        </SegmentedControlItem>
      </Tip>
      {allowGrid && (
        <Tip content="Compact grid" side="top">
          <SegmentedControlItem value="grid" className="dk-eps-seg-btn" aria-label="Compact grid">
            <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden>
              <rect x="2.5" y="2.5" width="4.2" height="4.2" rx="1.2" fill="currentColor" />
              <rect x="7.9" y="2.5" width="4.2" height="4.2" rx="1.2" fill="currentColor" opacity="0.7" />
              <rect x="13.3" y="2.5" width="4.2" height="4.2" rx="1.2" fill="currentColor" opacity="0.45" />
              <rect x="2.5" y="7.9" width="4.2" height="4.2" rx="1.2" fill="currentColor" opacity="0.7" />
              <rect x="7.9" y="7.9" width="4.2" height="4.2" rx="1.2" fill="currentColor" />
              <rect x="13.3" y="7.9" width="4.2" height="4.2" rx="1.2" fill="currentColor" opacity="0.7" />
              <rect x="2.5" y="13.3" width="4.2" height="4.2" rx="1.2" fill="currentColor" opacity="0.45" />
              <rect x="7.9" y="13.3" width="4.2" height="4.2" rx="1.2" fill="currentColor" opacity="0.7" />
              <rect x="13.3" y="13.3" width="4.2" height="4.2" rx="1.2" fill="currentColor" />
            </svg>
          </SegmentedControlItem>
        </Tip>
      )}
    </SegmentedControl>
  );
});

/**
 * Compact numbered episode grid for long-running anime (>100 episodes), designed in Polarity's Family
 * surface language and powered by `@ui-sdk/react` (`Tooltip` with shared payload preview + `Toggle` filters).
 */
export const EpisodeGrid = memo(function EpisodeGrid({
  meta,
  episodes,
  totalCount,
  watchedTotal = 0,
  numbers,
  progress,
  upNextId,
  upNextNumber,
  onJumpUpNext,
  flagFor,
  fallbackBg,
  runtime,
  isPlayable,
  onPlay,
}: {
  meta?: Meta;
  episodes: readonly Video[];
  totalCount?: number;
  watchedTotal?: number;
  numbers?: Map<string, number>;
  progress: Map<string, Progress>;
  upNextId?: string;
  upNextNumber?: number;
  onJumpUpNext?: () => void;
  flagFor?: (v: Video) => EpisodeFlags | undefined;
  fallbackBg?: string;
  runtime?: string;
  isPlayable?: (v: Video) => boolean;
  onPlay: (v: Video) => void;
}) {
  const [reversed, setReversed] = useState(false);
  const [hideFiller, setHideFiller] = useState(false);
  const [hideWatched, setHideWatched] = useState(false);

  const threshold = watchedFraction();
  const fallbackStill = fallbackBg ?? cardArtUrl(meta?.background, "landscape");

  const { tiles, fillerCount, recapCount, watchedInSlice, upcomingCount } = useMemo(() => {
    let fillers = 0;
    let recaps = 0;
    let watchedCount = 0;
    let upcoming = 0;
    const built: TilePayload[] = episodes.map((video) => {
      const number = numbers?.get(video.id) ?? video.episode;
      const p = progress.get(video.id);
      const fraction = p && p.duration > 0 ? p.position / p.duration : 0;
      const watched = fraction >= threshold;
      const inProgress = fraction > 0 && !watched;
      const flag = flagFor?.(video);
      const openable = isPlayable ? isPlayable(video) : isOpenable(video);
      const unreleased = !openable;
      if (flag?.filler) fillers++;
      if (flag?.recap) recaps++;
      if (watched) watchedCount++;
      if (unreleased) upcoming++;
      return {
        video,
        number,
        flag,
        progress: p,
        watched,
        inProgress,
        fraction,
        unreleased,
        isUpNext: video.id === upNextId,
        fallbackStill,
        runtime,
      };
    });
    return { tiles: built, fillerCount: fillers, recapCount: recaps, watchedInSlice: watchedCount, upcomingCount: upcoming };
  }, [episodes, numbers, progress, threshold, flagFor, isPlayable, upNextId, fallbackStill, runtime]);

  const visible = useMemo(() => {
    let out = tiles;
    if (hideFiller && fillerCount > 0) out = out.filter((t) => !t.flag?.filler);
    if (hideWatched && watchedInSlice > 0) out = out.filter((t) => !t.watched);
    if (reversed) out = [...out].reverse();
    return out;
  }, [tiles, hideFiller, fillerCount, hideWatched, watchedInSlice, reversed]);

  // Single delegated context-menu handler instead of allocating 100-1,100 closures + episodeEntry objects per render.
  const visibleRef = useRef(visible);
  visibleRef.current = visible;
  const handleContextMenu = useCallback(
    (e: ReactMouseEvent<HTMLElement>) => {
      if (!meta) return;
      const cell = (e.target as Element | null)?.closest<HTMLElement>("[data-ep-idx]");
      if (!cell) return;
      const tile = visibleRef.current[Number(cell.dataset.epIdx)];
      if (!tile || tile.unreleased) return;
      const evt =
        !e.clientX && !e.clientY
          ? ({
              ...e,
              currentTarget: cell,
              preventDefault: () => e.preventDefault(),
              stopPropagation: () => e.stopPropagation(),
            } as ReactMouseEvent<HTMLElement>)
          : e;
      cardMenu(meta, episodeEntry(meta, tile.video, tile.progress), { episode: true }).onContextMenu(evt);
    },
    [meta],
  );

  const total = totalCount ?? episodes.length;
  const pct = total > 0 ? Math.min(100, Math.round((watchedTotal / total) * 100)) : 0;
  const upNextInSlice = !!upNextId && tiles.some((t) => t.isUpNext);
  const upNextProgress = upNextId ? progress.get(upNextId) : undefined;
  const upNextFraction = upNextProgress && upNextProgress.duration > 0 ? upNextProgress.position / upNextProgress.duration : 0;
  const isWatching = upNextFraction > 0 && upNextFraction < threshold;
  const activeLabel = isWatching ? "Watching" : "Up next";

  return (
    <div className="dk-epg">
      <div className="dk-epg-head">
        <div className="dk-epg-summary">
          {watchedTotal > 0 ? (
            <>
              <span className="dk-epg-stat tabular">
                <strong>{watchedTotal.toLocaleString()}</strong> / {total.toLocaleString()} watched
              </span>
              <span className="dk-epg-bar" aria-hidden>
                <i style={{ transform: `scaleX(${pct / 100})` }} />
              </span>
            </>
          ) : (
            <span className="dk-epg-stat tabular">{total.toLocaleString()} episodes</span>
          )}
          {onJumpUpNext && upNextNumber != null && !upNextInSlice && (
            <button type="button" className="dk-epg-jump" onClick={onJumpUpNext}>
              <IconPlay size={10} />
              <span>{activeLabel} · Ep {upNextNumber}</span>
            </button>
          )}
        </div>

        <div className="dk-epg-tools">
          {fillerCount > 0 && (
            <Toggle
              className="dk-epg-toggle"
              pressed={hideFiller}
              onPressedChange={setHideFiller}
              aria-label={hideFiller ? "Show filler episodes" : "Hide filler episodes"}
            >
              <span className="dk-epg-dot" data-kind="filler" aria-hidden />
              <span>{hideFiller ? "Filler hidden" : "Hide filler"}</span>
            </Toggle>
          )}
          {watchedInSlice > 0 && (
            <Tip content={hideWatched ? "Show watched episodes" : "Hide watched episodes"} side="top">
              <Toggle
                className="dk-epg-toggle"
                pressed={hideWatched}
                onPressedChange={setHideWatched}
                aria-label={hideWatched ? "Show watched episodes" : "Hide watched episodes"}
              >
                <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
                  {hideWatched ? (
                    <>
                      <path d="M2 8s2.4-4 6-4 6 4 6 4-2.4 4-6 4-6-4-6-4z" />
                      <path d="M2.5 2.5l11 11" />
                    </>
                  ) : (
                    <>
                      <path d="M2 8s2.4-4 6-4 6 4 6 4-2.4 4-6 4-6-4-6-4z" />
                      <circle cx="8" cy="8" r="1.8" />
                    </>
                  )}
                </svg>
                <span>{hideWatched ? "Unwatched" : "Hide watched"}</span>
              </Toggle>
            </Tip>
          )}
          <Tip content={reversed ? "Oldest first" : "Newest first"} side="top">
            <Toggle
              className="dk-epg-toggle dk-epg-toggle-ico"
              pressed={reversed}
              onPressedChange={setReversed}
              aria-label={reversed ? "Sort ascending" : "Sort descending"}
            >
              <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
                <path d="M5 3v10M2.8 5.2L5 3l2.2 2.2M11 13V3M8.8 10.8L11 13l2.2-2.2" />
              </svg>
            </Toggle>
          </Tip>
        </div>
      </div>

      {visible.length === 0 ? (
        <p className="dk-t-empty">No episodes match the active filters in this range.</p>
      ) : (
        <Tooltip delay={200} closeDelay={60} type="description">
          {visible.length > WINDOW_THRESHOLD ? (
            <VirtualizedTileGrid visible={visible} onPlay={onPlay} onContextMenu={handleContextMenu} />
          ) : (
            <ol className="dk-epg-grid" aria-label="Episodes" onContextMenu={handleContextMenu}>
              {visible.map((tile, idx) => (
                <EpisodeTile key={tile.video.id} index={idx} tile={tile} onPlay={onPlay} />
              ))}
            </ol>
          )}
          <TooltipContent<TilePayload> className="dk-epg-tip scheme-dark" side="top" sideOffset={8} collisionPadding={14}>
            {({ payload }) => (payload ? <EpisodeTilePreview payload={payload} /> : null)}
          </TooltipContent>
        </Tooltip>
      )}

      {(upNextInSlice || watchedInSlice > 0 || fillerCount > 0 || recapCount > 0 || upcomingCount > 0) && (
        <div className="dk-epg-legend" aria-hidden>
          {upNextInSlice && (
            <span className="dk-epg-key">
              <i className="dk-epg-swatch" data-kind="next" />
              {activeLabel}
            </span>
          )}
          {watchedInSlice > 0 && (
            <span className="dk-epg-key">
              <i className="dk-epg-swatch" data-kind="watched" />
              Watched
            </span>
          )}
          {fillerCount > 0 && (
            <span className="dk-epg-key">
              <i className="dk-epg-swatch" data-kind="filler" />
              Filler ({fillerCount})
            </span>
          )}
          {recapCount > 0 && (
            <span className="dk-epg-key">
              <i className="dk-epg-swatch" data-kind="recap" />
              Recap ({recapCount})
            </span>
          )}
          {upcomingCount > 0 && (
            <span className="dk-epg-key">
              <i className="dk-epg-swatch" data-kind="upcoming" />
              Upcoming
            </span>
          )}
        </div>
      )}
    </div>
  );
});

/** Row-windowed tile grid activated when filtering/searching returns >100 episodes (e.g. 1,100-ep anime). */
const VirtualizedTileGrid = memo(function VirtualizedTileGrid({
  visible,
  onPlay,
  onContextMenu,
}: {
  visible: readonly TilePayload[];
  onPlay: (v: Video) => void;
  onContextMenu: (e: ReactMouseEvent<HTMLElement>) => void;
}) {
  const rowsRef = useRef<HTMLDivElement>(null);
  const [cols, setCols] = useState(10);

  useEffect(() => {
    const el = rowsRef.current;
    if (!el) return;
    const host = el.closest<HTMLElement>(".dk-dlg") ?? el;
    const sync = (w: number) => {
      const next = colsForDialogWidth(w);
      setCols((prev) => (prev === next ? prev : next));
    };
    sync(host.clientWidth);
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(([entry]) => sync(entry.contentRect.width));
    ro.observe(host);
    return () => ro.disconnect();
  }, []);

  const rowCount = Math.ceil(visible.length / cols);
  const win = useVerticalWindow(rowsRef, rowCount, { estimateRowHeight: 48, overscan: 6, threshold: 10 });
  const rowIndices = useMemo(() => {
    const out: number[] = [];
    for (let r = win.start; r < win.end; r++) out.push(r);
    return out;
  }, [win.start, win.end]);

  return (
    <div ref={rowsRef} className="dk-epg-rows" role="list" aria-label="Episodes" onContextMenu={onContextMenu}>
      {win.topPx > 0 && <div data-spacer aria-hidden style={{ height: win.topPx }} />}
      {rowIndices.map((rowIdx) => {
        const start = rowIdx * cols;
        const end = Math.min(visible.length, start + cols);
        return (
          <ol key={rowIdx} className="dk-epg-grid dk-epg-row" role="presentation">
            {visible.slice(start, end).map((tile, offset) => (
              <EpisodeTile key={tile.video.id} index={start + offset} tile={tile} onPlay={onPlay} />
            ))}
          </ol>
        );
      })}
      {win.bottomPx > 0 && <div data-spacer aria-hidden style={{ height: win.bottomPx }} />}
    </div>
  );
});

const EpisodeTile = memo(function EpisodeTile({
  index,
  tile,
  onPlay,
}: {
  index: number;
  tile: TilePayload;
  onPlay: (v: Video) => void;
}) {
  const { video: v, number, flag, watched, inProgress, fraction, unreleased, isUpNext } = tile;
  const labelParts = [`Play episode ${number}`];
  if (v.title?.trim()) labelParts.push(v.title.trim());
  if (flag?.filler) labelParts.push("Filler");
  if (flag?.recap) labelParts.push("Recap");
  if (watched) labelParts.push("Watched");
  if (unreleased) labelParts.push("Upcoming");

  return (
    <li className="dk-epg-cell" data-ep-idx={index}>
      <TooltipTrigger
        payload={tile}
        className="dk-epg-tile tabular"
        aria-label={labelParts.join(" · ")}
        disabled={unreleased}
        data-up-next={isUpNext || undefined}
        data-watched={watched || undefined}
        data-progress={inProgress || undefined}
        data-filler={flag?.filler || undefined}
        data-recap={flag?.recap && !flag?.filler ? true : undefined}
        data-unreleased={unreleased || undefined}
        onClick={() => !unreleased && onPlay(v)}
      >
        {isUpNext ? (
          <span className="dk-epg-next-num">
            <IconPlay size={10} />
            <span>{number}</span>
          </span>
        ) : (
          <span className="dk-epg-num">{number}</span>
        )}
        {!flag?.filler && flag?.recap && (
          <span className="dk-epg-tag" data-kind="recap" aria-hidden>
            R
          </span>
        )}
        {watched && !isUpNext && (
          <span className="dk-epg-check" aria-hidden>
            <IconCheck size={9} stroke={3.2} />
          </span>
        )}
        {inProgress && (
          <span className="dk-epg-tile-prog" aria-hidden>
            <i style={{ width: `${Math.min(100, Math.round(fraction * 100))}%` }} />
          </span>
        )}
      </TooltipTrigger>
    </li>
  );
});

function EpisodeTilePreview({ payload }: { payload: TilePayload }) {
  const { video: v, number, flag, progress, watched, inProgress, fraction, unreleased, fallbackStill, runtime } = payload;
  const still = v.thumbnail ? sizedArt(v.thumbnail, "w300") : fallbackStill;
  const dateText = v.released ? tipDateFmt.format(new Date(v.released)) : undefined;
  const timeText = inProgress && progress ? formatRemaining(progress.position, progress.duration) : runtime;
  const title = v.title?.trim() || `Episode ${number}`;

  return (
    <div className="dk-epg-preview">
      {still && (
        <div className="dk-epg-preview-still">
          <Img src={still} fallbacks={fallbackStill && still !== fallbackStill ? [fallbackStill] : undefined} alt="" loading="eager" decoding="async" />
          {inProgress && (
            <span className="dk-epg-preview-prog" aria-hidden>
              <i style={{ width: `${Math.min(100, Math.round(fraction * 100))}%` }} />
            </span>
          )}
        </div>
      )}
      <div className="dk-epg-preview-body">
        <div className="dk-epg-preview-meta tabular">
          <span>EPISODE {number}</span>
          {flag?.filler && <span className="dk-ep-badge" data-kind="filler">Filler</span>}
          {flag?.recap && <span className="dk-ep-badge" data-kind="recap">Recap</span>}
          {watched && <span className="dk-ep-badge" data-kind="watched">Watched</span>}
          {unreleased && <span className="dk-ep-badge">Upcoming</span>}
        </div>
        <strong className="dk-epg-preview-title">{title}</strong>
        {(dateText || timeText) && (
          <span className="dk-epg-preview-sub tabular">
            {[unreleased && dateText ? (isReleased(v) ? dateText : `Coming ${dateText}`) : dateText, !unreleased ? timeText : undefined]
              .filter(Boolean)
              .join(" · ")}
          </span>
        )}
      </div>
    </div>
  );
}
