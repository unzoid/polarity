import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { formatTime } from "../../lib/format";
import { preloadImage } from "../../lib/net";
import type { LivePreviewProvider, LivePreviewState } from "../../lib/playback";
import type { SeekCue, SeekTrack, SkipSegments, Span } from "../../lib/types";
import { bindMediaEvents } from "../shared/player/playerUi";
import { isMpv, type MediaLike, type MpvChapter } from "./mpvMedia";

const PREVIEW_W = 240;
const SEGMENT_KINDS = ["recap", "intro", "outro", "postCredits"] as const;
const SEGMENT_LABEL: Record<(typeof SEGMENT_KINDS)[number], string> = { recap: "Recap", intro: "Intro", outro: "Credits", postCredits: "Post-Credits" };
const SCRUB_EVENTS = ["play", "playing", "pause", "seeked", "timeupdate", "progress", "loadedmetadata", "emptied"] as const;
const CHAPTER_EVENTS = ["chapters", "loadedmetadata", "durationchange"] as const;

export function Scrubber({ media: video, previews, livePreview, span, segments, active = true, onSeek, onScrubChange }: {
  span?: Span | null; segments?: SkipSegments | null; media: MediaLike | null; previews?: SeekTrack | null;
  livePreview?: LivePreviewProvider | null; active?: boolean; onSeek: (t: number) => void; onScrubChange?: (scrubbing: boolean) => void;
}) {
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
  const resolvedSegments = useMemo<SkipSegments | undefined>(
    () => (segments ? { ...segments, intro: segments.intro ?? span ?? null } : span ? { intro: span } : undefined),
    [segments, span],
  );

  const placeTip = (f: number) => {
    const w = barWidth.current || bar.current?.clientWidth || 0, tw = tipWidth.current;
    if (!tip.current || w <= 0) return;
    tip.current.style.transform = `translateX(${Math.min(Math.max(tw / 2, w - tw / 2), Math.max(tw / 2, f * w)) - tw / 2}px)`;
  };
  const measureBar = () => { const r = bar.current?.getBoundingClientRect(); if (r) { barLeft.current = r.left; barWidth.current = r.width; } };
  const syncPlayhead = (f: number) => {
    const w = barWidth.current || bar.current?.clientWidth || 0;
    if (fill.current) fill.current.style.transform = `scaleX(${f})`;
    if (knob.current) knob.current.style.translate = `${f * w}px 0`;
  };

  useEffect(() => {
    measureBar();
    const el = bar.current, tipEl = tip.current;
    if (tipEl) tipWidth.current = tipEl.offsetWidth;
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => {
      measureBar();
      if (tip.current) tipWidth.current = tip.current.offsetWidth;
      if (hoverFrac.current != null) placeTip(hoverFrac.current);
    });
    if (el) ro.observe(el);
    if (tipEl) ro.observe(tipEl);
    return () => ro.disconnect();
  }, []);

  useEffect(() => () => { if (scrubbing.current != null) { scrubbing.current = null; scrubChangeRef.current?.(false); } }, []);
  useEffect(() => {
    if (!video) return;
    const sync = () => { setChapters(isMpv(video) ? [...video.chapters] : []); setDur(video.duration || 0); };
    sync();
    return bindMediaEvents(video, CHAPTER_EVENTS, sync);
  }, [video]);
  useEffect(() => { [...new Set(previews?.cues.map((c) => c.sheet))].slice(0, 2).forEach(preloadImage); }, [previews]);

  useEffect(() => {
    if (previews || !livePreview) return setLiveUnavailable(false);
    const apply = (s: LivePreviewState) => {
      if (s.unavailable) return setLiveUnavailable(true);
      setLiveUnavailable(false);
      const box = preview.current, img = liveImg.current;
      if (box) {
        box.dataset.loading = s.loading ? "true" : "false";
        box.dataset.hasFrame = s.frame ? "true" : "false";
        if (s.frame && s.frame.width > 0 && s.frame.height > 0) box.style.height = `${Math.round((PREVIEW_W * s.frame.height) / s.frame.width)}px`;
      }
      if (img && s.frame && img.src !== s.frame.dataUrl) img.src = s.frame.dataUrl;
    };
    apply(livePreview.getState());
    return livePreview.subscribe(apply);
  }, [previews, livePreview]);

  useLayoutEffect(() => {
    if (!video || !active) return;
    let raf = 0;
    const paintOnce = () => {
      const d = video.duration || 0, w = barWidth.current || bar.current?.clientWidth || 0;
      syncPlayhead(Math.min(1, Math.max(0, scrubbing.current ?? (d ? video.currentTime / d : 0))));
      if (!buffered.current) return;
      let bStart = 0, bEnd = 0;
      if (d > 0 && video.buffered.length > 0) {
        const now = video.currentTime;
        for (let i = 0; i < video.buffered.length; i++) {
          const s = video.buffered.start(i), e = video.buffered.end(i);
          if (s <= now + 1 && e >= now - 1) {
            bStart = s; bEnd = e;
            for (let j = i + 1; j < video.buffered.length && video.buffered.start(j) <= bEnd + 1; j++) bEnd = Math.max(bEnd, video.buffered.end(j));
            break;
          }
        }
      }
      const spanFrac = d > 0 ? Math.min(1, Math.max(0, (bEnd - bStart) / d)) : 0;
      buffered.current.style.transform = spanFrac > 0 ? `translateX(${Math.max(0, (bStart / d) * w)}px) scaleX(${spanFrac})` : "scaleX(0)";
    };
    const loop = () => { raf = 0; paintOnce(); if (!video.paused || scrubbing.current != null) raf = requestAnimationFrame(loop); };
    const onDiscrete = () => { paintOnce(); if ((!video.paused || scrubbing.current != null) && !raf) raf = requestAnimationFrame(loop); };
    onDiscrete();
    const off = bindMediaEvents(video, SCRUB_EVENTS, onDiscrete);
    return () => { if (raf) cancelAnimationFrame(raf); off(); };
  }, [video, active]);

  const fractionAt = (clientX: number) => {
    if (barWidth.current <= 0) measureBar();
    return barWidth.current > 0 ? Math.min(1, Math.max(0, (clientX - barLeft.current) / barWidth.current)) : 0;
  };

  const showTip = (clientX: number, f = fractionAt(clientX)) => {
    hoverFrac.current = f;
    if (hover.current) hover.current.style.transform = `scaleX(${f})`;
    placeTip(f);
    const t = f * (video?.duration || 0);
    const label = segmentLabelAt(resolvedSegments, t) ?? chapterTitleAt(chapters, t);
    const nextText = label ? `${formatTime(t)} · ${label}` : formatTime(t);
    if (tipTextRef.current !== nextText) { tipTextRef.current = nextText; if (tipTime.current) tipTime.current.textContent = nextText; }
    if (previews) {
      const el = tile.current, durationMs = (video?.duration || 0) * 1000;
      const cue = el && durationMs ? nearestCue(previews.cues, t * 1000 + (previews.sourceDurationMs ? previews.sourceDurationMs - durationMs : 0)) : undefined;
      if (el && cue && cue.w > 0 && cue.h > 0) {
        if (preview.current) preview.current.style.height = `${Math.round((PREVIEW_W * cue.h) / cue.w)}px`;
        Object.assign(el.style, { width: `${cue.w}px`, height: `${cue.h}px`, backgroundImage: `url("${cue.sheet}")`, backgroundPosition: `-${cue.x}px -${cue.y}px`, transform: `scale(${PREVIEW_W / cue.w})` });
        preloadImage(cue.sheet);
      }
    } else if (usingLive) livePreview?.request(t, scrubbing.current != null);
    return f;
  };

  const firstCue = previews?.cues[0];
  const initialPreviewH = firstCue && firstCue.w > 0 && firstCue.h > 0 ? Math.round((PREVIEW_W * firstCue.h) / firstCue.w) : Math.round((PREVIEW_W * 9) / 16);

  return (
    <div
      className="scrubber" ref={bar} role="slider" aria-label="Seek" aria-valuemin={0}
      aria-valuemax={Math.round(video?.duration || 0)} aria-valuenow={Math.round(video?.currentTime || 0)} tabIndex={-1}
      onPointerEnter={measureBar}
      onPointerDown={(e) => {
        if (e.button !== 0 || dragPointer.current !== null || (e.pointerType === "touch" && !e.isPrimary)) return;
        measureBar(); dragPointer.current = e.pointerId; e.currentTarget.setPointerCapture(e.pointerId);
        const f = fractionAt(e.clientX);
        scrubbing.current = f; e.currentTarget.dataset.scrubbing = "true"; scrubChangeRef.current?.(true); syncPlayhead(f); showTip(e.clientX, f);
      }}
      onPointerMove={(e) => {
        if (scrubbing.current != null) { if (dragPointer.current !== null && dragPointer.current !== e.pointerId) return; const f = showTip(e.clientX); scrubbing.current = f; syncPlayhead(f); return; }
        showTip(e.clientX);
      }}
      onPointerUp={(e) => {
        if (scrubbing.current == null || (dragPointer.current !== null && dragPointer.current !== e.pointerId)) return;
        dragPointer.current = null; e.currentTarget.dataset.scrubbing = "false"; scrubChangeRef.current?.(false);
        onSeek(fractionAt(e.clientX) * (video?.duration || 0));
        requestAnimationFrame(() => (scrubbing.current = null));
      }}
      onPointerCancel={(e) => {
        if (dragPointer.current !== null && dragPointer.current !== e.pointerId) return;
        dragPointer.current = null; const was = scrubbing.current != null; scrubbing.current = null;
        e.currentTarget.dataset.scrubbing = "false"; if (was) scrubChangeRef.current?.(false);
      }}
      onPointerLeave={() => { if (scrubbing.current == null) { hoverFrac.current = null; livePreview?.cancel(); } }}
    >
      <div className="scrubber-track">
        <div className="scrubber-buffered" ref={buffered} />
        <div className="scrubber-hover" ref={hover} />
        <div className="scrubber-fill" ref={fill} />
        {resolvedSegments && dur > 0 && SEGMENT_KINDS.map((kind) => {
          const sp = resolvedSegments[kind];
          if (!sp) return null;
          const start = Math.max(0, sp.start), end = Math.min(dur, sp.end);
          return end > start ? <div key={kind} className={kind === "intro" ? "scrubber-segment scrubber-intro" : "scrubber-segment"} data-kind={kind} title={SEGMENT_LABEL[kind]} style={{ left: `${(start / dur) * 100}%`, width: `${((end - start) / dur) * 100}%` }} /> : null;
        })}
        {dur > 0 && chapters.map((c, i) => (c.time > 0.5 && c.time < dur - 0.5 ? <div key={i} className="scrubber-chapter" style={{ left: `${(c.time / dur) * 100}%` }} /> : null))}
      </div>
      <div className="scrubber-knob" ref={knob} />
      <div className="scrubber-tip" data-preview={hasPreview} ref={tip}>
        {hasPreview && (
          <div className="scrubber-preview" ref={preview} data-live={usingLive || undefined} data-loading={usingLive ? "false" : undefined} data-has-frame={usingLive ? "false" : undefined} style={{ width: PREVIEW_W, height: initialPreviewH }}>
            {previews ? <div className="scrubber-tile" ref={tile} /> : <img className="scrubber-live-img" ref={liveImg} alt="" draggable={false} />}
          </div>
        )}
        <span className="scrubber-time t-caption tabular" ref={tipTime}>0:00</span>
      </div>
    </div>
  );
}

function segmentLabelAt(segments: SkipSegments | undefined, t: number): string | undefined {
  if (!segments) return undefined;
  for (const kind of SEGMENT_KINDS) { const sp = segments[kind]; if (sp && t >= sp.start && t < sp.end) return SEGMENT_LABEL[kind]; }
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
