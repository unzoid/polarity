import "./abLoop.css";
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { formatTime } from "../../lib/format";
import { t as tr, useT } from "../../lib/i18n";
import { preloadImage } from "../../lib/net";
import type { LivePreviewProvider, LivePreviewState } from "../../lib/playback";
import type { AbLoopState, VideoBookmark } from "../../lib/playback/bookmarks";
import type { SeekCue, SeekTrack, SkipSegments, Span } from "../../lib/types";
import { bindMediaEvents } from "../shared/player/playerUi";
import { isMpv, type MediaLike, type MpvChapter } from "./mpvMedia";

const PREVIEW_W = 240;
const BOOKMARK_HIT_PX = 10;
const SEGMENT_KINDS = ["recap", "intro", "outro", "postCredits"] as const;
type SegmentKind = (typeof SEGMENT_KINDS)[number];
function segmentLabel(kind: SegmentKind): string {
  switch (kind) {
    case "recap": return tr("player.chapters.recap");
    case "intro": return tr("player.chapters.intro");
    case "outro": return tr("player.chapters.credits");
    case "postCredits": return tr("player.chapters.postCredits");
  }
}
const PLAYHEAD_EVENTS = ["play", "playing", "pause", "timeupdate", "seeking", "seeked"] as const;
const BUFFER_EVENTS = ["progress", "seeked", "loadedmetadata", "durationchange", "emptied"] as const;
const CHAPTER_EVENTS = ["chapters", "loadedmetadata", "durationchange"] as const;
const finiteDuration = (v: MediaLike | null | undefined): number => {
  const d = v?.duration ?? 0;
  return Number.isFinite(d) && d > 0 ? d : 0;
};

export const Scrubber = memo(function Scrubber({
  media: video,
  previews,
  livePreview,
  span,
  segments,
  abLoop,
  bookmarks,
  active = true,
  passive = false,
  onSeek,
  onScrubChange,
}: {
  span?: Span | null;
  segments?: SkipSegments | null;
  abLoop?: AbLoopState | null;
  bookmarks?: readonly VideoBookmark[] | null;
  media: MediaLike | null;
  previews?: SeekTrack | null;
  livePreview?: LivePreviewProvider | null;
  active?: boolean;
  passive?: boolean;
  onSeek: (t: number) => void;
  onScrubChange?: (scrubbing: boolean) => void;
}) {
  const i18nT = useT();
  const bar = useRef<HTMLDivElement>(null), fill = useRef<HTMLDivElement>(null), buffered = useRef<HTMLDivElement>(null);
  const hover = useRef<HTMLDivElement>(null), knob = useRef<HTMLDivElement>(null), tip = useRef<HTMLDivElement>(null);
  const tipTime = useRef<HTMLSpanElement>(null), preview = useRef<HTMLDivElement>(null), tile = useRef<HTMLDivElement>(null), liveImg = useRef<HTMLImageElement>(null);
  const barWidth = useRef(0), barLeft = useRef(0), tipWidth = useRef(0), tipTextRef = useRef("0:00");
  const scrubbing = useRef<number | null>(null), dragPointer = useRef<number | null>(null), hoverFrac = useRef<number | null>(null);
  const scrubChangeRef = useRef(onScrubChange);
  scrubChangeRef.current = onScrubChange;
  const [chapters, setChapters] = useState<MpvChapter[]>([]), [dur, setDur] = useState(0), [liveUnavailable, setLiveUnavailable] = useState(false);

  const usingLive = !previews && !!livePreview && !liveUnavailable;
  const hasPreview = !!previews || usingLive;
  const firstCue = previews?.cues[0];
  const initialPreviewH = firstCue && firstCue.w > 0 && firstCue.h > 0 ? Math.round((PREVIEW_W * firstCue.h) / firstCue.w) : Math.round((PREVIEW_W * 9) / 16);

  // Deduplication refs so 1000Hz pointermove & rAF loops never perform redundant DOM writes.
  const lastCueRef = useRef<SeekCue | null>(null);
  const lastSheetRef = useRef<string | null>(null);
  const lastTileWRef = useRef(firstCue && firstCue.w > 0 ? firstCue.w : 0);
  const lastTileHRef = useRef(firstCue && firstCue.h > 0 ? firstCue.h : 0);
  const lastPreviewHRef = useRef(initialPreviewH);
  const lastTipXRef = useRef<number | null>(null);
  const lastHoverRef = useRef<number | null>(null);
  const lastFillRef = useRef("");
  const lastKnobRef = useRef("");
  const lastBufferedRef = useRef("");
  const lastLiveT = useRef<number | null>(null);
  const lastLiveScrub = useRef<boolean | null>(null);

  // rAF-coalescing state for pointermove (prevents 1000Hz mouse DOM thrash).
  const moveRaf = useRef(0);
  const pendingMove = useRef<{ clientX: number; dragging: boolean } | null>(null);

  const resolvedSegments = useMemo<SkipSegments | undefined>(
    () => (segments ? { ...segments, intro: segments.intro ?? span ?? null } : span ? { intro: span } : undefined),
    [segments, span],
  );

  const placeTip = (f: number) => {
    const w = barWidth.current || bar.current?.clientWidth || 0;
    let tw = tipWidth.current;
    if (tw <= 0 && tip.current) {
      tw = tip.current.offsetWidth;
      tipWidth.current = tw;
    }
    if (!tip.current || w <= 0) return;
    const x = Math.min(Math.max(tw / 2, w - tw / 2), Math.max(tw / 2, f * w));
    const tx = x - tw / 2;
    if (lastTipXRef.current !== tx) {
      lastTipXRef.current = tx;
      tip.current.style.transform = `translate3d(${tx}px, 0, 0)`;
    }
  };
  const measureBar = () => { const r = bar.current?.getBoundingClientRect(); if (r) { barLeft.current = r.left; barWidth.current = r.width; } };
  const repaintRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    measureBar();
    const el = bar.current, tipEl = tip.current;
    if (tipEl) tipWidth.current = tipEl.offsetWidth;
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => {
      measureBar();
      if (tip.current) tipWidth.current = tip.current.offsetWidth;
      if (hoverFrac.current != null) placeTip(hoverFrac.current);
      repaintRef.current?.();
    });
    if (el) ro.observe(el);
    if (tipEl) ro.observe(tipEl);
    return () => ro.disconnect();
  }, []);

  useEffect(
    () => () => {
      if (moveRaf.current) {
        cancelAnimationFrame(moveRaf.current);
        moveRaf.current = 0;
      }
      pendingMove.current = null;
      if (scrubbing.current != null) {
        scrubbing.current = null;
        scrubChangeRef.current?.(false);
      }
    },
    [],
  );

  useEffect(() => {
    if (!video) return;
    const sync = () => { setChapters(isMpv(video) ? [...video.chapters] : []); setDur(finiteDuration(video)); };
    sync();
    return bindMediaEvents(video, CHAPTER_EVENTS, sync);
  }, [video]);

  // Warm the first sheets so the first hover isn't blank, and reset tile cache when previews change.
  useEffect(() => {
    lastCueRef.current = null;
    lastSheetRef.current = null;
    const fc = previews?.cues[0];
    lastTileWRef.current = fc && fc.w > 0 ? fc.w : 0;
    lastTileHRef.current = fc && fc.h > 0 ? fc.h : 0;
    lastPreviewHRef.current = fc && fc.w > 0 && fc.h > 0 ? Math.round((PREVIEW_W * fc.h) / fc.w) : Math.round((PREVIEW_W * 9) / 16);
    [...new Set(previews?.cues.map((c) => c.sheet))].slice(0, 2).forEach(preloadImage);
  }, [previews]);

  // Live keyless thumbnails: write image updates straight to the DOM refs so scrubbing stays zero-render.
  useEffect(() => {
    if (previews || !livePreview) return setLiveUnavailable(false);
    const apply = (s: LivePreviewState) => {
      if (s.unavailable) return setLiveUnavailable(true);
      setLiveUnavailable(false);
      const box = preview.current, img = liveImg.current;
      if (box) {
        const loadingStr = s.loading ? "true" : "false";
        const frameStr = s.frame ? "true" : "false";
        if (box.dataset.loading !== loadingStr) box.dataset.loading = loadingStr;
        if (box.dataset.hasFrame !== frameStr) box.dataset.hasFrame = frameStr;
        if (s.frame && s.frame.width > 0 && s.frame.height > 0) {
          const nextH = Math.round((PREVIEW_W * s.frame.height) / s.frame.width);
          if (nextH !== lastPreviewHRef.current) {
            lastPreviewHRef.current = nextH;
            box.style.height = `${nextH}px`;
          }
        }
      }
      if (img && s.frame && img.src !== s.frame.dataUrl) img.src = s.frame.dataUrl;
    };
    apply(livePreview.getState());
    return livePreview.subscribe(apply);
  }, [previews, livePreview]);

  // Paint loop: runs only while the controls are visible (`active`) and not covered by a sheet (`!passive`),
  // and only while playing or scrubbing. Buffered ranges update on discrete buffer events rather than every rAF.
  useLayoutEffect(() => {
    if (!video || !active) return;
    let raf = 0;
    const paintPlayhead = () => {
      const d = finiteDuration(video);
      const f = Math.min(1, Math.max(0, scrubbing.current ?? (d ? video.currentTime / d : 0)));
      const w = barWidth.current || bar.current?.clientWidth || 0;
      const fillVal = `scaleX(${f})`;
      if (fill.current && lastFillRef.current !== fillVal) {
        lastFillRef.current = fillVal;
        fill.current.style.transform = fillVal;
      }
      const knobVal = `${f * w}px 0`;
      if (knob.current && lastKnobRef.current !== knobVal) {
        lastKnobRef.current = knobVal;
        knob.current.style.translate = knobVal;
      }
    };
    const paintBuffered = () => {
      if (!buffered.current) return;
      const d = finiteDuration(video);
      const w = barWidth.current || bar.current?.clientWidth || 0;
      let bStart = 0;
      let bEnd = 0;
      if (d > 0 && video.buffered.length > 0) {
        const now = video.currentTime;
        for (let i = 0; i < video.buffered.length; i++) {
          const s = video.buffered.start(i);
          const e = video.buffered.end(i);
          if (s <= now + 1 && e >= now - 1) {
            bStart = s;
            bEnd = e;
            for (let j = i + 1; j < video.buffered.length && video.buffered.start(j) <= bEnd + 1; j++) {
              bEnd = Math.max(bEnd, video.buffered.end(j));
            }
            break;
          }
        }
      }
      const spanFrac = d > 0 ? Math.min(1, Math.max(0, (bEnd - bStart) / d)) : 0;
      const startPx = d > 0 ? Math.max(0, (bStart / d) * w) : 0;
      const bufVal = spanFrac > 0 ? `translate3d(${startPx}px, 0, 0) scaleX(${spanFrac})` : "scaleX(0)";
      if (lastBufferedRef.current !== bufVal) {
        lastBufferedRef.current = bufVal;
        buffered.current.style.transform = bufVal;
      }
    };
    const shouldLoop = () => (!passive && !video.paused) || scrubbing.current != null;
    const loop = () => {
      raf = 0;
      paintPlayhead();
      if (shouldLoop()) raf = requestAnimationFrame(loop);
    };
    const startLoop = () => { if (!raf) raf = requestAnimationFrame(loop); };
    const onPlayheadEvent = () => { paintPlayhead(); if (shouldLoop()) startLoop(); };
    const onBufferEvent = () => { paintBuffered(); paintPlayhead(); if (shouldLoop()) startLoop(); };
    repaintRef.current = () => {
      paintPlayhead();
      paintBuffered();
    };
    paintPlayhead();
    paintBuffered();
    if (shouldLoop()) startLoop();
    const offPlayhead = bindMediaEvents(video, PLAYHEAD_EVENTS, onPlayheadEvent);
    const offBuffer = bindMediaEvents(video, BUFFER_EVENTS, onBufferEvent);
    return () => {
      repaintRef.current = null;
      if (raf) cancelAnimationFrame(raf);
      offPlayhead();
      offBuffer();
    };
  }, [video, active, passive]);

  const fractionAt = (clientX: number) => {
    if (barWidth.current <= 0) measureBar();
    return barWidth.current > 0 ? Math.min(1, Math.max(0, (clientX - barLeft.current) / barWidth.current)) : 0;
  };

  const showTile = (seconds: number) => {
    const el = tile.current;
    const durationMs = finiteDuration(video) * 1000;
    if (!el || !previews || !durationMs) return;
    const offset = previews.sourceDurationMs ? previews.sourceDurationMs - durationMs : 0;
    const cue = nearestCue(previews.cues, seconds * 1000 + offset);
    if (!cue || !(cue.w > 0) || !(cue.h > 0)) return;
    // Deduplicate identical cues (~10s spans) so pointer moves within the same cue do zero DOM work.
    if (cue === lastCueRef.current) return;
    lastCueRef.current = cue;

    const nextPreviewH = Math.round((PREVIEW_W * cue.h) / cue.w);
    if (preview.current && lastPreviewHRef.current !== nextPreviewH) {
      lastPreviewHRef.current = nextPreviewH;
      preview.current.style.height = `${nextPreviewH}px`;
    }
    if (lastTileWRef.current !== cue.w || lastTileHRef.current !== cue.h) {
      lastTileWRef.current = cue.w;
      lastTileHRef.current = cue.h;
      el.style.width = `${cue.w}px`;
      el.style.height = `${cue.h}px`;
      el.style.transform = `scale(${PREVIEW_W / cue.w})`;
    }
    if (lastSheetRef.current !== cue.sheet) {
      lastSheetRef.current = cue.sheet;
      el.style.backgroundImage = `url("${cue.sheet}")`;
      preloadImage(cue.sheet);
    }
    el.style.backgroundPosition = `-${cue.x}px -${cue.y}px`;
  };

  const showTip = (clientX: number, f = fractionAt(clientX)) => {
    hoverFrac.current = f;
    if (hover.current && lastHoverRef.current !== f) {
      lastHoverRef.current = f;
      hover.current.style.transform = `scaleX(${f})`;
    }
    placeTip(f);
    const d = finiteDuration(video);
    const t = f * d;
    const w = barWidth.current || bar.current?.clientWidth || 0;
    const label =
      bookmarkLabelNear(bookmarks, t, d, w) ??
      segmentLabelAt(resolvedSegments, t) ??
      chapterTitleAt(chapters, t);
    const nextText = label ? `${formatTime(t)} · ${label}` : formatTime(t);
    if (tipTextRef.current !== nextText) {
      tipTextRef.current = nextText;
      if (tipTime.current) tipTime.current.textContent = nextText;
    }
    if (previews) showTile(t);
    else if (usingLive) {
      const isScrub = scrubbing.current != null;
      if (lastLiveT.current !== t || lastLiveScrub.current !== isScrub) {
        lastLiveT.current = t;
        lastLiveScrub.current = isScrub;
        livePreview?.request(t, isScrub);
      }
    }
    return f;
  };

  const syncPlayhead = (f: number) => {
    const w = barWidth.current || bar.current?.clientWidth || 0;
    const fillVal = `scaleX(${f})`;
    if (fill.current && lastFillRef.current !== fillVal) {
      lastFillRef.current = fillVal;
      fill.current.style.transform = fillVal;
    }
    const knobVal = `${f * w}px 0`;
    if (knob.current && lastKnobRef.current !== knobVal) {
      lastKnobRef.current = knobVal;
      knob.current.style.translate = knobVal;
    }
  };

  const applyPointerMoveRef = useRef((clientX: number, dragging: boolean) => {
    const f = showTip(clientX);
    if (dragging) {
      scrubbing.current = f;
      syncPlayhead(f);
    }
  });
  applyPointerMoveRef.current = (clientX: number, dragging: boolean) => {
    const f = showTip(clientX);
    if (dragging) {
      scrubbing.current = f;
      syncPlayhead(f);
    }
  };

  const cancelPendingMove = () => {
    if (moveRaf.current) {
      cancelAnimationFrame(moveRaf.current);
      moveRaf.current = 0;
    }
    pendingMove.current = null;
  };

  const onMoveFrame = () => {
    const next = pendingMove.current;
    if (next) {
      pendingMove.current = null;
      applyPointerMoveRef.current(next.clientX, next.dragging);
      moveRaf.current = requestAnimationFrame(onMoveFrame);
    } else {
      moveRaf.current = 0;
    }
  };

  const tileInitStyle = useMemo(
    () =>
      firstCue && firstCue.w > 0 && firstCue.h > 0
        ? { width: firstCue.w, height: firstCue.h, transform: `scale(${PREVIEW_W / firstCue.w})` }
        : undefined,
    [firstCue],
  );

  const abA = dur > 0 && abLoop?.a != null ? Math.min(dur, Math.max(0, abLoop.a)) : null;
  const abB = dur > 0 && abLoop?.b != null ? Math.min(dur, Math.max(0, abLoop.b)) : null;
  const hasAbRange = abA != null && abB != null && abB > abA;
  const hasPins = dur > 0 && (abA != null || abB != null || (bookmarks != null && bookmarks.length > 0));

  return (
    <div
      className="scrubber" ref={bar} role="slider" aria-label={i18nT("player.scrubber.seekAria")} aria-valuemin={0}
      aria-valuemax={Math.round(finiteDuration(video))} aria-valuenow={Math.round(Number.isFinite(video?.currentTime) ? video!.currentTime : 0)} tabIndex={-1}
      onPointerEnter={measureBar}
      onPointerDown={(e) => {
        if (e.button !== 0 || dragPointer.current !== null || (e.pointerType === "touch" && !e.isPrimary)) return;
        cancelPendingMove();
        measureBar();
        dragPointer.current = e.pointerId;
        e.currentTarget.setPointerCapture(e.pointerId);
        const f = fractionAt(e.clientX);
        scrubbing.current = f; e.currentTarget.dataset.scrubbing = "true"; scrubChangeRef.current?.(true); syncPlayhead(f); showTip(e.clientX, f);
      }}
      onPointerMove={(e) => {
        const dragging = scrubbing.current != null;
        if (dragging && dragPointer.current !== null && dragPointer.current !== e.pointerId) return;
        // Leading + trailing rAF coalescing: 0ms latency on the first move, at most 1 DOM update per frame at 1000Hz.
        if (!moveRaf.current) {
          applyPointerMoveRef.current(e.clientX, dragging);
          moveRaf.current = requestAnimationFrame(onMoveFrame);
        } else {
          pendingMove.current = { clientX: e.clientX, dragging };
        }
      }}
      onPointerUp={(e) => {
        if (scrubbing.current == null || (dragPointer.current !== null && dragPointer.current !== e.pointerId)) return;
        cancelPendingMove();
        dragPointer.current = null;
        const f = fractionAt(e.clientX);
        syncPlayhead(f);
        e.currentTarget.dataset.scrubbing = "false";
        scrubChangeRef.current?.(false);
        const d = finiteDuration(video);
        if (d > 0) onSeek(f * d);
        // Hold the knob where it was dropped until the video catches up.
        requestAnimationFrame(() => (scrubbing.current = null));
      }}
      onPointerCancel={(e) => {
        if (dragPointer.current !== null && dragPointer.current !== e.pointerId) return;
        cancelPendingMove();
        dragPointer.current = null;
        const was = scrubbing.current != null;
        scrubbing.current = null;
        e.currentTarget.dataset.scrubbing = "false";
        if (was) scrubChangeRef.current?.(false);
      }}
      onPointerLeave={() => {
        if (scrubbing.current == null) {
          cancelPendingMove();
          hoverFrac.current = null;
          lastLiveT.current = null;
          lastLiveScrub.current = null;
          livePreview?.cancel();
        }
      }}
    >
      <div className="scrubber-track">
        <div className="scrubber-buffered" ref={buffered} />
        <div className="scrubber-hover" ref={hover} />
        <div className="scrubber-fill" ref={fill} />
        {resolvedSegments && dur > 0 && SEGMENT_KINDS.map((kind) => {
          const sp = resolvedSegments[kind];
          if (!sp) return null;
          const start = Math.max(0, sp.start), end = Math.min(dur, sp.end);
          return end > start ? <div key={kind} className={kind === "intro" ? "scrubber-segment scrubber-intro" : "scrubber-segment"} data-kind={kind} title={segmentLabel(kind)} style={{ left: `${(start / dur) * 100}%`, width: `${((end - start) / dur) * 100}%` }} /> : null;
        })}
        {hasAbRange && (
          <div
            className="scrubber-ab-range"
            style={{ left: `${(abA / dur) * 100}%`, width: `${((abB - abA) / dur) * 100}%` }}
          />
        )}
        {dur > 0 && chapters.map((c, i) => (c.time > 0.5 && c.time < dur - 0.5 ? <div key={i} className="scrubber-chapter" style={{ left: `${(c.time / dur) * 100}%` }} /> : null))}
      </div>
      {hasPins && (
        <div className="scrubber-pins" aria-hidden="true">
          {abA != null && <div className="scrubber-ab-tick" data-point="a" style={{ left: `${(abA / dur) * 100}%` }} />}
          {abB != null && <div className="scrubber-ab-tick" data-point="b" style={{ left: `${(abB / dur) * 100}%` }} />}
          {bookmarks?.map((bm) => {
            const clamped = Math.min(dur, Math.max(0, bm.time));
            return (
              <div
                key={bm.id}
                className="scrubber-bookmark"
                data-bookmark-id={bm.id}
                style={{ left: `${(clamped / dur) * 100}%` }}
              />
            );
          })}
        </div>
      )}
      <div className="scrubber-knob" ref={knob} />
      <div className="scrubber-tip" data-preview={hasPreview} ref={tip}>
        {hasPreview && (
          <div className="scrubber-preview" ref={preview} data-live={usingLive || undefined} data-loading={usingLive ? "false" : undefined} data-has-frame={usingLive ? "false" : undefined} style={{ width: PREVIEW_W, height: initialPreviewH }}>
            {previews ? <div className="scrubber-tile" ref={tile} style={tileInitStyle} /> : <img className="scrubber-live-img" ref={liveImg} alt="" draggable={false} />}
          </div>
        )}
        <span className="scrubber-time t-caption tabular" ref={tipTime}>0:00</span>
      </div>
    </div>
  );
});

function bookmarkLabelNear(
  bookmarks: readonly VideoBookmark[] | null | undefined,
  t: number,
  dur: number,
  barW: number,
): string | undefined {
  if (!bookmarks?.length || !(dur > 0)) return undefined;
  const threshold = barW > 0 ? Math.max(0.5, (BOOKMARK_HIT_PX / barW) * dur) : Math.max(1, dur * 0.01);
  let closest: VideoBookmark | undefined;
  let bestDist = threshold;
  for (let i = 0; i < bookmarks.length; i++) {
    const bm = bookmarks[i];
    const dist = Math.abs(bm.time - t);
    if (dist <= bestDist) {
      bestDist = dist;
      closest = bm;
    }
  }
  return closest ? (closest.label.trim() || tr("player.bookmarks.defaultLabel")) : undefined;
}
function segmentLabelAt(segments: SkipSegments | undefined, t: number): string | undefined {
  if (!segments) return undefined;
  for (const kind of SEGMENT_KINDS) { const sp = segments[kind]; if (sp && t >= sp.start && t < sp.end) return segmentLabel(kind); }
}
function chapterTitleAt(chapters: MpvChapter[], t: number): string | undefined {
  let active: MpvChapter | undefined;
  for (const c of chapters) { if (c.time <= t) active = c; else break; }
  return active?.title?.trim() || undefined;
}
function nearestCue(cues: SeekCue[], ms: number): SeekCue | undefined {
  if (!cues.length) return undefined;
  let lo = 0, hi = cues.length - 1;
  while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (cues[mid].startMs <= ms) lo = mid; else hi = mid - 1; }
  const cue = cues[lo], next = cues[lo + 1];
  return next && ms - cue.startMs > cue.endMs - ms ? next : cue;
}
