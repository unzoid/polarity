import "./videoAdjust.css";
import { memo, useLayoutEffect, useMemo, useRef } from "react";
import { formatTime } from "../../lib/format";
import {
  activeChapterIndex,
  adjacentChapterTime,
  buildChapterList,
  type ChapterItem,
} from "../../lib/playback/videoFilters";
import type { SkipSegments } from "../../lib/types";
import { ChevronLeft, ChevronRight } from "../icons";
import type { MpvChapter } from "./mpvMedia";

export interface ChapterListProps {
  chapters: readonly MpvChapter[];
  currentTime: number;
  duration: number;
  segments?: SkipSegments | null;
  onSeek: (seconds: number) => void;
  /** Re-centers the active chapter in the scrollable list when opened. Defaults to true. */
  open?: boolean;
  /** Optional callback fired after a chapter row is selected. */
  onSelect?: (chapter: ChapterItem) => void;
  className?: string;
}

/**
 * Compact monochrome chapter navigation panel for Polarity's video player.
 * Displays MKV/mpv chapters (or synthesized SkipSegments markers when the file has no chapters),
 * highlights the currently playing chapter, auto-scrolls it into view on open, and provides
 * standard Previous/Next chapter controls (with the 3-second restart rule).
 */
export const ChapterList = memo(function ChapterList({
  chapters,
  currentTime,
  duration,
  segments,
  onSeek,
  open = true,
  onSelect,
  className,
}: ChapterListProps) {
  const listRef = useRef<HTMLDivElement>(null);
  const scrolledForOpen = useRef(false);

  const items = useMemo(
    () => buildChapterList(chapters, duration, segments),
    [chapters, duration, segments],
  );

  const activeIdx = useMemo(
    () => activeChapterIndex(items, currentTime),
    [items, currentTime],
  );

  const prevTime = useMemo(
    () => adjacentChapterTime(items, currentTime, -1),
    [items, currentTime],
  );
  const nextTime = useMemo(
    () => adjacentChapterTime(items, currentTime, 1),
    [items, currentTime],
  );

  useLayoutEffect(() => {
    if (!open) {
      scrolledForOpen.current = false;
      return;
    }
    if (scrolledForOpen.current || activeIdx < 0) return;
    const list = listRef.current;
    const activeEl = list?.querySelector<HTMLElement>('[aria-current="true"]');
    if (!list || !activeEl) return;
    scrolledForOpen.current = true;
    if (list.clientHeight > 0) {
      list.scrollTop = Math.max(0, activeEl.offsetTop - list.clientHeight / 2 + activeEl.offsetHeight / 2);
    } else {
      activeEl.scrollIntoView?.({ block: "center" });
    }
  }, [open, activeIdx]);

  if (items.length === 0) {
    return (
      <div className={className ? `va-chapters ${className}` : "va-chapters"}>
        <p className="va-ch-empty">No chapters available for this video.</p>
      </div>
    );
  }

  const fromSegments = items[0]?.source === "segment";
  const summaryText =
    activeIdx >= 0
      ? `${activeIdx + 1} / ${items.length}`
      : `${items.length} ${items.length === 1 ? "chapter" : "chapters"}`;

  return (
    <div className={className ? `va-chapters ${className}` : "va-chapters"}>
      <div className="va-ch-toolbar">
        <div className="va-ch-summary">
          <span className="va-ch-count tabular">{summaryText}</span>
          {fromSegments && <span className="va-ch-source">Markers</span>}
        </div>
        <div className="va-ch-nav" role="group" aria-label="Chapter navigation">
          <button
            type="button"
            className="va-ch-nav-btn"
            aria-label="Previous chapter"
            disabled={prevTime === null}
            onClick={() => prevTime !== null && onSeek(prevTime)}
          >
            <ChevronLeft size={14} />
            <span>Prev</span>
          </button>
          <button
            type="button"
            className="va-ch-nav-btn"
            aria-label="Next chapter"
            disabled={nextTime === null}
            onClick={() => nextTime !== null && onSeek(nextTime)}
          >
            <span>Next</span>
            <ChevronRight size={14} />
          </button>
        </div>
      </div>

      <div
        ref={listRef}
        className="va-ch-list"
        role="list"
        aria-label="Chapters"
        data-nav-scroll="center"
        data-nav-group=""
      >
        {items.map((ch, i) => {
          const isActive = i === activeIdx;
          const progress =
            isActive && ch.duration > 0
              ? Math.min(1, Math.max(0, (currentTime - ch.time) / ch.duration))
              : 0;

          return (
            <button
              key={ch.id}
              type="button"
              role="listitem"
              className="va-ch-row"
              data-active={isActive || undefined}
              aria-current={isActive ? "true" : undefined}
              onClick={() => {
                onSeek(ch.time);
                onSelect?.(ch);
              }}
            >
              <span className="va-ch-bar" aria-hidden />
              <span className="va-ch-idx tabular">{i + 1}</span>
              <span className="va-ch-title" title={ch.title}>
                {ch.title}
              </span>
              <span className="va-ch-times tabular">
                <span className="va-ch-start">{formatTime(ch.time)}</span>
                {ch.duration > 0 && (
                  <span className="va-ch-dur" aria-label={`Duration ${formatTime(ch.duration)}`}>
                    {formatTime(ch.duration)}
                  </span>
                )}
              </span>
              {isActive && ch.duration > 0 && (
                <span className="va-ch-progress" aria-hidden>
                  <span style={{ transform: `scaleX(${progress})` }} />
                </span>
              )}
            </button>
          );
        })}
      </div>
    </div>
  );
});
