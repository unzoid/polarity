import "./videoAdjust.css";
import { memo, useLayoutEffect, useMemo, useRef } from "react";
import { formatTime } from "../../lib/format";
import { useT } from "../../lib/i18n";
import {
  activeChapterIndex,
  buildChapterList,
  type ChapterItem,
} from "../../lib/playback/videoFilters";
import type { SkipSegments } from "../../lib/types";
import { Check } from "../icons";
import type { MpvChapter } from "./mpvMedia";

/** Max preceding-keyframe distance (seconds) to keep a just-clicked chapter highlighted before playback crosses its start. */
const CHAPTER_KEYFRAME_GRACE_S = 8;

export function formatChapterDetail(ch: Pick<ChapterItem, "time" | "duration">): string {
  const start = formatTime(ch.time);
  return ch.duration > 0 ? `${start} · ${formatTime(ch.duration)}` : start;
}

export function resolveActiveChapterId(
  items: readonly ChapterItem[],
  currentTime: number,
  picked: { id: string; time: number } | null,
): string | undefined {
  const idx = activeChapterIndex(items, currentTime);
  const naturalId = idx >= 0 ? items[idx].id : undefined;
  if (picked && currentTime < picked.time && picked.time - currentTime <= CHAPTER_KEYFRAME_GRACE_S) {
    return picked.id;
  }
  return naturalId;
}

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
 * Minimal chapter radio list matching Polarity's Subtitles picker: checkmark on the active row,
 * chapter title above a muted start/duration line, and instant click-to-seek.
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
  const t = useT();
  const listRef = useRef<HTMLDivElement>(null);
  const scrolledForOpen = useRef(false);

  const items = useMemo(
    () => buildChapterList(chapters, duration, segments),
    [chapters, duration, segments, t],
  );

  const activeIdx = useMemo(
    () => activeChapterIndex(items, currentTime),
    [items, currentTime],
  );

  useLayoutEffect(() => {
    if (!open) {
      scrolledForOpen.current = false;
      return;
    }
    if (scrolledForOpen.current || activeIdx < 0) return;
    const list = listRef.current;
    const activeEl = list?.querySelector<HTMLElement>('[aria-checked="true"]');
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
        <p className="va-ch-empty">{t("player.chapters.empty")}</p>
      </div>
    );
  }

  return (
    <div className={className ? `va-chapters ${className}` : "va-chapters"}>
      <div
        ref={listRef}
        className="va-ch-list"
        role="radiogroup"
        aria-label={t("player.chapters.title")}
        data-nav-scroll="center"
        data-nav-group=""
      >
        {items.map((ch, i) => {
          const selected = i === activeIdx;
          return (
            <button
              key={ch.id}
              type="button"
              role="radio"
              aria-checked={selected}
              className="va-ch-row"
              onClick={() => {
                onSeek(ch.time);
                onSelect?.(ch);
              }}
            >
              <span className="va-ch-check" aria-hidden>
                {selected && <Check size={18} strokeWidth={2.2} />}
              </span>
              <span className="va-ch-text">
                <span className="va-ch-label">{ch.title}</span>
                <span className="va-ch-detail tabular">{formatChapterDetail(ch)}</span>
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
});
