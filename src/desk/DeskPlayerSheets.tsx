import { Fragment, memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent, type ReactNode, type RefObject } from "react";
import { DownloadButton } from "../components/DownloadButton";
import { Info, Instant, LastUsed } from "../components/icons";
import { Img } from "../components/Img";
import { BookmarksPopover } from "../components/player/BookmarksPopover";
import { formatChapterDetail, resolveActiveChapterId } from "../components/player/ChapterList";
import { isMpv, type MediaLike, type MpvChapter } from "../components/player/mpvMedia";
import type { OptionItem } from "../components/player/OptionsOverlay";
import { useStepSlider } from "../components/player/SpeedLine";
import { useMediaTime } from "../components/player/useMediaTime";
import { VideoAdjustSettings } from "../components/player/VideoAdjustSettings";
import { VideoBackdrop } from "../components/player/VideoBackdrop";
import { usePagedOptions } from "../components/shared/player/playerUi";
import { SourceFilterBar } from "../components/SourceFilters";
import { useSourceRowPress } from "../components/SourceInfo";
import { StillPlaceholder } from "../components/StillPlaceholder";
import { Tip } from "../components/ui/Tooltip";
import { airLabel, formatRemaining, shortRuntime } from "../lib/format";
import { useT } from "../lib/i18n";
import { episodeState, watchedFraction } from "../lib/library";
import { os } from "../lib/platform";
import type { useSourceFilters } from "../lib/playback";
import { EMPTY_AB_LOOP, type AbLoopState, type VideoBookmark } from "../lib/playback/bookmarks";
import { SLEEP_CHOICES, sleepChoiceLabel, type SleepChoice } from "../lib/playback/sleepTimer";
import { buildChapterList, DEFAULT_VIDEO_ADJUST, type VideoAdjust } from "../lib/playback/videoFilters";
import type { ContentType, Meta, Progress, SkipSegments, SubtitleStyle, Video } from "../lib/types";
import { useLayer } from "../lib/ui";
import { appleCornerPath } from "../lib/ui/cornerSmoothing";
import { IconPlayRing } from "../phone/icons";
import { playSound } from "../tv/sounds";
import { focusEl, KEY_DIRS, move, navigables, nearest, ownsArrows } from "../tv/spatial";
import { useTvMode } from "../tv/tvMode";
import { IconCheck, IconPlayerClose, IconShuffle, IconTune } from "./DeskPlayerIcons";
import { DeskSoundSettings, DeskSubtitleStyle } from "./DeskSubtitleStyle";
import { SeasonChooser, type SeasonOption } from "./SeasonChooser";

export type DeskSheetKind = "speed" | "sleep" | "tracks" | "episodes" | "sources" | "party" | "bookmarks" | "chapters" | "picture";

const EMPTY_CHAPTERS: readonly MpvChapter[] = [];
const NOOP = () => {};

const EXIT_MS = 180;
const EP_WINDOW_THRESHOLD = 24;
const EP_WINDOW_OVERSCAN = 8;
const EP_ESTIMATE_ROW_H = 156;
const EP_ESTIMATE_GAP = 24;
// Thumbnail-resolution canvas sizes: blurred once in 2D canvas and GPU-upscaled to cover the sheet
// with zero full-res CSS blur or backdrop-filter overhead.
const FROST_SIZE = { top: [144, 72] as const, right: [72, 144] as const, bottom: [144, 36] as const };
const THUMB_W = 29, THUMB_H = 19;
const THUMB_PATH = appleCornerPath({ width: THUMB_W, height: THUMB_H, radius: THUMB_H / 2, smoothing: 60 });

export interface DeskPlayerSheetsProps {
  media: MediaLike | null; options: DeskSheetKind | null; instant: boolean; onClose: () => void;
  speeds: number[]; rate: number; onRate: (r: number) => void; speedLabel: (r: number) => string;
  type: ContentType; sleepChoice: SleepChoice; onSleepChoice: (c: SleepChoice) => void;
  audioOptions: OptionItem[]; audioValue?: string; onSelectAudio: (id: string) => void;
  canAudioSettings: boolean; audioSettingsOpen: boolean; onToggleAudioSettings: () => void;
  audioDelay: number; onAudioDelay: (seconds: number) => void;
  subOptions: OptionItem[]; subValue?: string; onSelectSub: (id: string) => void; subsLoading: boolean;
  subSettingsOpen: boolean; onToggleSubSettings: () => void; subStyle: SubtitleStyle; onSubStyleChange: (patch: Partial<SubtitleStyle>) => void;
  subDelay: number; onSubDelay: (seconds: number) => void; onStepLine?: (by: 1 | -1) => void;
  secondSubtitles: boolean; onSecondSubtitlesChange?: (on: boolean) => void; secondSubValue?: string; onSelectSecondSub?: (id: string) => void;
  canPosition: boolean; local: boolean; meta?: Meta;
  seasonGroups: SeasonOption[]; shownSeason?: number; onSeason: (id: number) => void;
  episodes: Video[]; numbers?: Map<string, number>; playing: string; progress: Map<string, Progress>;
  still: (v: Video) => string | undefined; onPlayEpisode: (id: string) => void; folderItems: OptionItem[];
  shuffling: boolean; onToggleShuffle: () => void;
  sourceFilters: ReturnType<typeof useSourceFilters>; hiddenSources: number; sourceOptions: OptionItem[];
  currentSource?: string; sourcesEmpty?: string; onSelectSource: (id: string) => void;
  canParty: boolean; partyPanel: ReactNode;
  videoId?: string;
  abLoop?: AbLoopState;
  onSetAbA?: (time?: number) => void;
  onSetAbB?: (time?: number) => void;
  onClearAbLoop?: () => void;
  onSeekTo?: (t: number) => void;
  onSeekChapter?: (t: number) => void;
  onBookmarkAdded?: (bookmark: VideoBookmark) => void;
  chapters?: readonly MpvChapter[];
  segments?: SkipSegments | null;
  videoAdjust?: VideoAdjust;
  onVideoAdjustChange?: (next: VideoAdjust) => void;
  videoAdjustRemember?: boolean;
  onVideoAdjustRememberChange?: (remember: boolean) => void;
}

function DeskSheet({ open, side, kind, label, media, onClose, instant = false, expanded = false, children }: {
  open: boolean; side: "top" | "bottom" | "right"; kind: DeskSheetKind; label: string;
  media: MediaLike | null; onClose: () => void; instant?: boolean; expanded?: boolean; children: ReactNode | (() => ReactNode);
}) {
  const tr = useT();
  const root = useRef<HTMLDivElement>(null);
  const [mounted, setMounted] = useState(open);
  useEffect(() => {
    if (open) return setMounted(true);
    const t = window.setTimeout(() => setMounted(false), instant ? 0 : EXIT_MS);
    return () => window.clearTimeout(t);
  }, [open, instant]);

  useLayer(root, open, onClose, { modal: true });
  const tv = useTvMode();
  useEffect(() => {
    if (!tv || !open) return;
    const frame = requestAnimationFrame(() => {
      const el = root.current;
      if (!el || (document.activeElement instanceof HTMLElement && document.activeElement !== el && el.contains(document.activeElement))) return;
      const chosen = el.querySelector<HTMLElement>('[role="slider"], [aria-checked="true"], [aria-current="true"]');
      const target = (chosen && (chosen.matches("button, [tabindex]") ? chosen : chosen.querySelector<HTMLElement>("button, [tabindex]"))) ?? navigables(el).find((n) => !n.classList.contains("dk-pl-sheet-close"));
      if (target) focusEl(target, false);
    });
    const onKey = (e: globalThis.KeyboardEvent) => {
      const dir = KEY_DIRS[e.key], t = e.target as HTMLElement | null;
      if (!dir || !root.current || !t) return;
      const list = t.closest<HTMLElement>('[role="listbox"]');
      const hasMod = e.shiftKey || e.ctrlKey || e.metaKey || e.altKey;
      if ((!list && !root.current.contains(t)) || t.closest('[role="slider"], input[type="range"]') || ownsArrows(t, hasMod ? undefined : dir)) return;
      e.preventDefault(); e.stopPropagation();
      if (list) { const next = nearest(t, navigables(list), dir); if (next) focusEl(next); return playSound(next ? "move" : "edge"); }
      playSound(move(dir) ? "move" : "edge");
    };
    window.addEventListener("keydown", onKey, true);
    return () => { cancelAnimationFrame(frame); window.removeEventListener("keydown", onKey, true); };
  }, [tv, open]);

  if (!open && !mounted) return null;
  return (
    <div
      ref={root} className="dk-pl-sheet-layer" data-side={side} data-kind={kind} data-open={open}
      data-instant={instant || undefined} data-expanded={expanded || undefined} role="dialog" aria-modal="true"
      aria-label={label} tabIndex={-1} data-layer="" data-nav-scope={tv ? "" : undefined}
      onPointerDown={(e) => { if (e.target === e.currentTarget && e.button === 0) { e.stopPropagation(); onClose(); } }}
      onClick={(e) => e.stopPropagation()}
    >
      <div className="dk-pl-sheet" data-side={side} data-kind={kind}>
        {media && !(os === "android" && isMpv(media)) && <VideoBackdrop media={media} className="dk-pl-frost" crop fade cropSize={FROST_SIZE[side]} cropFilter="blur(10px) saturate(92%)" />}
        <Tip content={tr("common.close")} shortcut="Esc" side="bottom">
          <button type="button" className="dk-pl-sheet-close" onClick={onClose} aria-label={tr("common.close")}><IconPlayerClose size={side === "bottom" ? 19 : 21} stroke={1.75} /></button>
        </Tip>
        {typeof children === "function" ? children() : children}
      </div>
    </div>
  );
}

function TrackRadioList({ options, value, onSelect, listRef, className, label, turn, navScroll, markCurrent, showHeadings, empty }: {
  options: { id: string; label: string; detail?: string; heading?: string; disabled?: boolean }[];
  value?: string; onSelect: (id: string) => void; listRef?: RefObject<HTMLDivElement | null>; className: string; label: string;
  turn?: "in" | "back"; navScroll?: boolean; markCurrent?: boolean; showHeadings?: boolean; empty?: string;
}) {
  return (
    <div ref={listRef} className={className} data-turn={turn} data-nav-scroll={navScroll ? "center" : undefined} data-nav-group={navScroll ? "" : undefined} role="radiogroup" aria-label={label}>
      {options.length === 0 && empty && <p className="dk-pl-empty">{empty}</p>}
      {options.map((o) => {
        const selected = o.id === value;
        return (
          <Fragment key={o.id}>
            {showHeadings && o.heading && <p className="dk-pl-group-heading">{o.heading}</p>}
            <button type="button" role="radio" aria-checked={selected} aria-current={(markCurrent && selected) || undefined} disabled={o.disabled} className="dk-pl-track-row" onClick={() => onSelect(o.id)}>
              <span className="dk-pl-track-check" aria-hidden>{selected && <IconCheck size={18} stroke={2.2} />}</span>
              <span className="dk-pl-track-text"><span className="dk-pl-track-label">{o.label}</span>{o.detail && <span className="dk-pl-track-detail">{o.detail}</span>}</span>
            </button>
          </Fragment>
        );
      })}
    </div>
  );
}

function DeskSpeedSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const t = useT();
  const { ref, at, last, frac, sliderProps } = useStepSlider(p.speeds, p.rate, p.onRate, 0);
  const trackRectRef = useRef<DOMRect | null>(null);
  const pick = (clientX: number) => {
    const r = trackRectRef.current ?? ref.current?.getBoundingClientRect();
    if (!r || r.width <= 0) return;
    const i = Math.round(Math.max(0, Math.min(1, (clientX - r.left) / r.width)) * last);
    if (p.speeds[i] !== p.rate) p.onRate(p.speeds[i]);
  };
  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || (e.pointerType === "touch" && !e.isPrimary)) return;
    trackRectRef.current = ref.current?.getBoundingClientRect() ?? null;
    e.currentTarget.setPointerCapture(e.pointerId);
    e.currentTarget.dataset.drag = "";
    pick(e.clientX);
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    if (e.currentTarget.hasPointerCapture(e.pointerId)) pick(e.clientX);
  };
  const onPointerUp = (e: PointerEvent<HTMLDivElement>) => {
    trackRectRef.current = null;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) delete e.currentTarget.dataset.drag;
  };
  useEffect(() => {
    if (!open) return;
    const frame = requestAnimationFrame(() => ref.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [open, ref]);

  return (
    <DeskSheet open={open} side="bottom" kind="speed" label={t("player.speed")} media={p.media} instant={p.instant} onClose={p.onClose}>
      {() => (
        <div className="dk-pl-speed">
          <div
            {...sliderProps}
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={onPointerUp}
            onPointerCancel={onPointerUp}
            className="dk-pl-speed-track"
            aria-valuetext={p.speedLabel(p.rate)}
          >
            <span className="dk-pl-speed-rail" aria-hidden><span className="dk-pl-speed-fill" style={{ transform: `scaleX(${frac})` }} /></span>
            <span className="dk-pl-speed-rider" style={{ transform: `translate3d(${frac * 100}%, 0, 0)` }} aria-hidden>
              <svg className="dk-pl-speed-thumb" width={THUMB_W} height={THUMB_H} viewBox={`0 0 ${THUMB_W} ${THUMB_H}`}>
                <path className="dk-pl-speed-thumb-ring" d={THUMB_PATH} /><path className="dk-pl-speed-thumb-fill" d={THUMB_PATH} />
              </svg>
            </span>
          </div>
          <div className="dk-pl-speed-stops" role="radiogroup" aria-label={t("player.chrome.speedChoicesAria")}>
            {p.speeds.map((s, i) => (
              <button key={s} type="button" role="radio" aria-checked={i === at} className="dk-pl-speed-stop" style={{ left: `${last ? (i / last) * 100 : 0}%` }} onClick={() => p.onRate(s)}>
                <span className="dk-pl-speed-val tabular">{s}x</span>{s === 1 && <span className="dk-pl-speed-norm">{t("player.chrome.speedNormal")}</span>}
              </button>
            ))}
          </div>
        </div>
      )}
    </DeskSheet>
  );
}

function DeskTracksSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const t = useT();
  const audioListRef = useRef<HTMLDivElement>(null), subListRef = useRef<HTMLDivElement>(null), secondListRef = useRef<HTMLDivElement>(null);
  const prev = useRef({ open, sub: p.subSettingsOpen, audio: p.audioSettingsOpen });
  const subTurn = useRef<"in" | "back" | undefined>(undefined), audioTurn = useRef<"in" | "back" | undefined>(undefined);
  if (!open) subTurn.current = audioTurn.current = undefined;
  else if (prev.current.open) {
    if (prev.current.sub !== p.subSettingsOpen) subTurn.current = p.subSettingsOpen ? "in" : "back";
    if (prev.current.audio !== p.audioSettingsOpen) audioTurn.current = p.audioSettingsOpen ? "in" : "back";
  }
  prev.current = { open, sub: p.subSettingsOpen, audio: p.audioSettingsOpen };

  useLayoutEffect(() => {
    if (!open) return;
    for (const ref of [audioListRef, subListRef, secondListRef]) {
      const list = ref.current, checked = list?.querySelector<HTMLElement>('[aria-checked="true"]');
      if (list && checked) list.scrollTop = Math.max(0, checked.offsetTop - list.clientHeight / 2 + checked.offsetHeight / 2);
    }
  }, [open, p.audioSettingsOpen, p.subSettingsOpen]);

  const showSecond = p.secondSubtitles && !!p.onSelectSecondSub && !p.subSettingsOpen;
  return (
    <DeskSheet open={open} side="top" kind="tracks" label={t("player.chrome.audioAndSubtitles")} media={p.media} instant={p.instant} expanded={p.subSettingsOpen} onClose={p.onClose}>
      {() => (
        <div key={p.subSettingsOpen ? "sub-style" : "tracks"} className="dk-pl-tracks" data-cols={p.subSettingsOpen ? 1 : showSecond ? 3 : 2} data-sub-settings={p.subSettingsOpen || undefined} data-turn={subTurn.current}>
          {!p.subSettingsOpen && (
            <section className="dk-pl-tracks-col">
              <div className="dk-pl-tracks-head">
                <h2 className="dk-pl-tracks-title">{t("player.audio")}</h2>
                {p.canAudioSettings && (
                  <Tip content={p.audioSettingsOpen ? t("player.tracks.backToAudio") : t("player.tracks.audioSettings")} side="top">
                    <button type="button" className="dk-pl-tune-btn" aria-pressed={p.audioSettingsOpen} aria-label={t("player.tracks.audioSettings")} onClick={p.onToggleAudioSettings}><IconTune size={16} /><span>{p.audioSettingsOpen ? t("player.tracks.tracks") : t("player.tracks.sound")}</span></button>
                  </Tip>
                )}
              </div>
              {p.audioSettingsOpen ? (
                <div key="audio-settings" className="dk-pl-tracks-scroll dk-pl-settings-body dk-pl-pane" data-turn={audioTurn.current}><DeskSoundSettings delay={p.audioDelay} onDelay={p.onAudioDelay} /></div>
              ) : (
                <TrackRadioList key="audio-list" listRef={audioListRef} className="dk-pl-tracks-scroll dk-pl-pane" turn={audioTurn.current} label={t("player.audio")} options={p.audioOptions} value={p.audioValue} onSelect={p.onSelectAudio} />
              )}
            </section>
          )}
          <section className="dk-pl-tracks-col" data-wide={p.subSettingsOpen || undefined}>
            <div className="dk-pl-tracks-head">
              <h2 className="dk-pl-tracks-title">{p.subSettingsOpen ? t("player.tracks.subtitleStyle") : t("player.subtitles")}</h2>
              <Tip content={p.subSettingsOpen ? t("player.tracks.backToSubtitles") : t("player.tracks.subtitleStyleDelay")} side="top">
                <button type="button" className="dk-pl-tune-btn" aria-pressed={p.subSettingsOpen} aria-label={t("player.tracks.subtitleSettings")} onClick={p.onToggleSubSettings}><IconTune size={16} /><span>{p.subSettingsOpen ? t("player.tracks.tracks") : t("player.tracks.style")}</span></button>
              </Tip>
            </div>
            {p.subSettingsOpen ? (
              <div className="dk-pl-tracks-scroll dk-pl-settings-body">
                <DeskSubtitleStyle style={p.subStyle} onChange={p.onSubStyleChange} delay={p.subDelay} onDelay={p.onSubDelay} onStepLine={p.onStepLine} second={p.onSecondSubtitlesChange ? { on: p.secondSubtitles, onChange: p.onSecondSubtitlesChange } : undefined} canPosition={p.canPosition} />
              </div>
            ) : (
              <TrackRadioList listRef={subListRef} className="dk-pl-tracks-scroll" navScroll showHeadings label={t("player.subtitles")} options={p.subOptions} value={p.subValue} onSelect={p.onSelectSub} empty={p.subsLoading ? t("common.loading") : undefined} />
            )}
          </section>
          {showSecond && (
            <section className="dk-pl-tracks-col">
              <div className="dk-pl-tracks-head"><h2 className="dk-pl-tracks-title">{t("player.tracks.secondSubtitles")}</h2></div>
              <TrackRadioList listRef={secondListRef} className="dk-pl-tracks-scroll" navScroll label={t("player.tracks.secondSubtitles")} options={p.subOptions} value={p.secondSubValue} onSelect={(id) => p.onSelectSecondSub?.(id)} />
            </section>
          )}
        </div>
      )}
    </DeskSheet>
  );
}

/**
 * Virtualizes the player Episodes drawer list inside `.dk-pl-ep-scroll` when `count > EP_WINDOW_THRESHOLD`.
 * Centers the initial window around `initialIndex` (the currently playing episode) so opening the drawer on a
 * 50-100+ episode season mounts only visible rows + overscan and scrolls directly to the current episode.
 */
function useDrawerWindow(
  scrollerRef: RefObject<HTMLDivElement | null>,
  listRef: RefObject<HTMLOListElement | null>,
  count: number,
  initialIndex: number,
  enabled: boolean,
  resetKey: string | undefined,
) {
  const active = enabled && count > EP_WINDOW_THRESHOLD;
  const clampedInit = Math.max(0, Math.min(Math.max(0, count - 1), initialIndex));
  const initialRange = () => {
    if (!active) return { start: 0, end: count };
    const start = Math.max(0, clampedInit - EP_WINDOW_OVERSCAN);
    const end = Math.min(count, Math.max(clampedInit + EP_WINDOW_OVERSCAN + 8, EP_WINDOW_OVERSCAN * 2 + 8));
    return { start, end };
  };
  const curKey = `${count}:${resetKey ?? ""}`;
  const [windowState, setWindowState] = useState(() => ({ key: curKey, range: initialRange() }));
  const range = windowState.key === curKey ? windowState.range : initialRange();
  if (windowState.key !== curKey) {
    setWindowState({ key: curKey, range });
  }
  const [metrics, setMetrics] = useState({ rowH: EP_ESTIMATE_ROW_H, gap: EP_ESTIMATE_GAP });
  const metricsRef = useRef(metrics);
  metricsRef.current = metrics;
  const calibratedKeyRef = useRef<string | null>(null);

  const calibrate = useCallback(() => {
    const scroller = scrollerRef.current;
    const list = listRef.current;
    if (!scroller || !list) return false;
    const rows = list.querySelectorAll<HTMLElement>(":scope > :not([data-spacer])");
    if (rows.length < 2) return false;
    let sum = 0;
    const n = Math.min(rows.length, 10);
    for (let i = 0; i < n; i++) sum += rows[i].offsetHeight;
    const avg = sum / n;
    if (!(avg > 40)) return false;
    const cs = getComputedStyle(list);
    const parsedGap = parseFloat(cs.rowGap || cs.gap);
    const gap = Number.isFinite(parsedGap) && parsedGap >= 0 ? parsedGap : EP_ESTIMATE_GAP;
    calibratedKeyRef.current = curKey;
    const prev = metricsRef.current;
    const oldStride = Math.max(40, prev.rowH + prev.gap);
    const newStride = Math.max(40, avg + gap);
    if (Math.abs(prev.rowH - avg) > 0.5 || Math.abs(prev.gap - gap) > 0.5) {
      metricsRef.current = { rowH: avg, gap };
      if (scroller.scrollTop > 0) {
        scroller.scrollTop = Math.round((scroller.scrollTop / oldStride) * newStride);
      }
      setMetrics({ rowH: avg, gap });
      return true;
    }
    return false;
  }, [scrollerRef, listRef, curKey]);

  useLayoutEffect(() => {
    if (!active) return;
    if (calibratedKeyRef.current !== curKey) calibrate();
  }, [active, curKey, calibrate]);

  useEffect(() => {
    if (!active) return;
    const scroller = scrollerRef.current;
    const list = listRef.current;
    if (!scroller || !list) return;

    let raf = 0;
    const compute = () => {
      raf = 0;
      if (calibratedKeyRef.current !== curKey && calibrate()) return;
      const { rowH, gap } = metricsRef.current;
      const stride = Math.max(40, rowH + gap);
      const visCount = Math.max(1, Math.ceil((scroller.clientHeight || 600) / stride));
      const maxStart = Math.max(0, count - visCount - EP_WINDOW_OVERSCAN);
      const visStart = Math.floor(Math.max(0, scroller.scrollTop) / stride);
      const nextStart = Math.min(maxStart, Math.max(0, visStart - EP_WINDOW_OVERSCAN));
      const nextEnd = Math.min(count, Math.max(nextStart + visCount + EP_WINDOW_OVERSCAN, visStart + visCount + EP_WINDOW_OVERSCAN));
      setWindowState((prev) => {
        if (prev.key !== curKey) return prev;
        if (prev.range.start === nextStart && prev.range.end === nextEnd) return prev;
        if (
          nextStart > 0 &&
          nextEnd < count &&
          Math.abs(prev.range.start - nextStart) < 2 &&
          Math.abs(prev.range.end - nextEnd) < 2
        ) {
          return prev;
        }
        return { key: curKey, range: { start: nextStart, end: nextEnd } };
      });
    };

    const onScroll = () => {
      if (!raf) raf = requestAnimationFrame(compute);
    };
    scroller.addEventListener("scroll", onScroll, { passive: true });
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(onScroll) : null;
    ro?.observe(scroller);
    return () => {
      cancelAnimationFrame(raf);
      scroller.removeEventListener("scroll", onScroll);
      ro?.disconnect();
    };
  }, [active, count, scrollerRef, listRef, curKey, calibrate]);

  if (!active) return { active: false, start: 0, end: count, topPx: 0, bottomPx: 0, stride: 0 };
  const { rowH, gap } = metrics;
  const stride = Math.max(40, rowH + gap);
  const maxStart = Math.max(0, count - 1);
  const start = Math.max(0, Math.min(range.start, maxStart));
  const end = Math.max(Math.min(count, start + 1), Math.min(range.end, count));
  const topPx = start > 0 ? Math.max(0, Math.round(start * stride - gap)) : 0;
  const bottomPx = end < count ? Math.max(0, Math.round((count - end) * stride - gap)) : 0;
  return { active: true, start, end, topPx, bottomPx, stride };
}

const DeskEpisodeRow = memo(function DeskEpisodeRow({ video: v, progress: p, watchedCut, current, num, thumb, meta, onPick }: {
  video: Video; progress: Progress | undefined; watchedCut: number; current: boolean; num: number; thumb: string | undefined; meta: Meta | undefined; onPick: (id: string) => void;
}) {
  const t = useT();
  const { released, openable, fraction, watched, inProgress } = episodeState(v, p, watchedCut);
  const runtime = inProgress && p ? formatRemaining(p.position, p.duration) : shortRuntime(meta?.runtime);
  return (
    <li className="dk-pl-ep-item" aria-current={current || undefined} data-unwatched={!watched || undefined}>
      <div className="dk-pl-ep-top">
        <button type="button" className="dk-pl-ep-btn" disabled={!openable} aria-disabled={current || undefined} aria-label={current ? t("player.episodes.itemAriaPlaying", { number: num, title: v.title }) : t("player.episodes.itemAria", { number: num, title: v.title })} onClick={() => { if (current || !openable) return; onPick(v.id); }}>
          <span className="dk-pl-ep-thumb" data-unwatched={!watched || undefined}>
            {thumb ? <Img src={thumb} alt="" loading="lazy" decoding="async" /> : <StillPlaceholder />}
            {!current && openable && <span className="dk-pl-ep-play" aria-hidden><IconPlayRing size={34} /></span>}
            {!watched && fraction > 0 && <span className="dk-pl-ep-bar" aria-hidden><span style={{ transform: `scaleX(${fraction})` }} /></span>}
          </span>
          <span className="dk-pl-ep-info">
            <span className="dk-pl-ep-title">{num}. {v.title?.trim() || t("media.episodeNumber", { episode: v.episode })}</span>
            <span className="dk-pl-ep-meta tabular">{released ? runtime : airLabel(v)}</span>
          </span>
        </button>
        {openable && meta && <DownloadButton item={meta} video={v} className="dk-pl-ep-dl" size={20} />}
      </div>
      {v.overview && <p className="dk-pl-ep-overview">{v.overview}</p>}
    </li>
  );
});

function DeskEpisodesSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const t = useT();
  const listRef = useRef<HTMLDivElement>(null);
  const olRef = useRef<HTMLOListElement>(null);
  const { onClose, onPlayEpisode } = p;
  const firstEp = p.episodes[0]?.id;
  const playingIdx = p.local ? 0 : Math.max(0, p.episodes.findIndex((v) => v.id === p.playing));
  const [openCycle, setOpenCycle] = useState({ open, gen: 0 });
  const openGen = open && !openCycle.open ? openCycle.gen + 1 : openCycle.gen;
  if (open !== openCycle.open) {
    setOpenCycle({ open, gen: openGen });
  }
  const windowResetKey = `${openGen}:${firstEp ?? ""}:${p.playing}`;
  // Keep windowing active during the brief exit animation so closing never mounts all episodes on frame 0.
  const win = useDrawerWindow(listRef, olRef, p.episodes.length, playingIdx, !p.local, windowResetKey);

  const handlePickEpisode = useCallback((id: string) => {
    onClose();
    onPlayEpisode(id);
  }, [onClose, onPlayEpisode]);

  useLayoutEffect(() => {
    if (!open) return;
    const list = listRef.current, active = list?.querySelector<HTMLElement>('[aria-current="true"]');
    if (list) list.scrollTop = active ? Math.max(0, active.offsetTop - list.clientHeight / 3) : 0;
  }, [open, firstEp, p.playing, win.stride]);

  const seasonLabel = p.seasonGroups.find((g) => g.id === p.shownSeason)?.label ?? (p.shownSeason != null ? t("media.seasonNumber", { season: p.shownSeason }) : t("player.episodes.title"));
  const watchedCut = watchedFraction();
  return (
    <DeskSheet open={open} side="right" kind="episodes" label={p.local ? t("player.episodes.inThisFolder") : t("player.episodes.title")} media={p.media} instant={p.instant} onClose={onClose}>
      {() => (
        <>
          <div className="dk-pl-drawer-head">
            {p.local ? <h2 className="dk-pl-drawer-title">{t("player.episodes.inThisFolder")}</h2> : p.seasonGroups.length > 1 ? (
              <SeasonChooser options={p.seasonGroups} value={p.shownSeason} currentLabel={seasonLabel} onPick={p.onSeason} triggerClassName="dk-pl-season-pill" popupClassName="dk-season-pop dk-season-pop-player" resetKey={open} />
            ) : <span className="dk-pl-season-pill dk-pl-season-static">{seasonLabel}</span>}
            {!p.local && (
              <Tip content={p.shuffling ? t("player.episodes.shuffleOn") : t("player.episodes.shuffleEpisodes")} side="top">
                <button type="button" className="dk-pl-head-icon" aria-pressed={p.shuffling} aria-label={t("player.episodes.shuffle")} onClick={p.onToggleShuffle}><IconShuffle size={18} /></button>
              </Tip>
            )}
          </div>
          <div ref={listRef} className="dk-pl-ep-scroll" data-nav-scroll="center" data-nav-group>
            {p.local ? (
              <TrackRadioList className="dk-pl-simple-list" label={t("player.episodes.inThisFolder")} markCurrent options={p.folderItems} value={p.playing} onSelect={(id) => { if (id === p.playing) return; handlePickEpisode(id); }} />
            ) : !p.episodes.length ? (
              <p className="dk-pl-empty">{t("player.episodes.noneInSeason")}</p>
            ) : (
              <ol ref={olRef} className="dk-pl-ep-list">
                {win.topPx > 0 && <li aria-hidden="true" data-spacer="" style={{ height: win.topPx, flex: "none" }} />}
                {(win.active ? p.episodes.slice(win.start, win.end) : p.episodes).map((v) => (
                  <DeskEpisodeRow
                    key={v.id}
                    video={v}
                    progress={p.progress.get(v.id)}
                    watchedCut={watchedCut}
                    current={v.id === p.playing}
                    num={p.numbers?.get(v.id) ?? v.episode}
                    thumb={p.still(v)}
                    meta={p.meta}
                    onPick={handlePickEpisode}
                  />
                ))}
                {win.bottomPx > 0 && <li aria-hidden="true" data-spacer="" style={{ height: win.bottomPx, flex: "none" }} />}
              </ol>
            )}
          </div>
        </>
      )}
    </DeskSheet>
  );
}

function DeskSourcesSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const t = useT();
  const { shown, remaining, listRef, sentinelRef, loadMore } = usePagedOptions(p.sourceOptions, p.currentSource, open);
  const tv = useTvMode();
  return (
    <DeskSheet open={open} side="right" kind="sources" label={t("player.sources")} media={p.media} instant={p.instant} onClose={p.onClose}>
      {() => (
        <>
          <div className="dk-pl-drawer-head dk-pl-sources-head">
            <h2 className="dk-pl-drawer-title">{t("player.sources")}</h2>
            <div className="dk-pl-sources-filters"><SourceFilterBar f={p.sourceFilters} tv={tv} note={p.hiddenSources > 0 ? t("player.sources.moreHiddenBySettings", { count: p.hiddenSources }) : undefined} /></div>
          </div>
          <div ref={listRef} className="dk-pl-ep-scroll dk-pl-sources-scroll" data-nav-scroll="center" data-nav-group role="radiogroup" aria-label={t("player.sources")}>
            {p.sourceOptions.length === 0 && p.sourcesEmpty && <p className="dk-pl-empty">{p.sourcesEmpty}</p>}
            {shown.map((o) => <Fragment key={o.id}>{o.heading && <p className="dk-pl-group-heading">{o.heading}</p>}<DeskSourceRow item={o} selected={o.id === p.currentSource} onSelect={p.onSelectSource} /></Fragment>)}
            {remaining > 0 && <div ref={sentinelRef} className="dk-pl-show-more"><button type="button" onClick={loadMore}>{t("player.sources.showMoreLeft", { count: remaining })}</button></div>}
          </div>
        </>
      )}
    </DeskSheet>
  );
}

const DeskSourceRow = memo(function DeskSourceRow({ item: o, selected, onSelect }: { item: OptionItem; selected: boolean; onSelect: (id: string) => void }) {
  const t = useT();
  const press = useSourceRowPress({ onPick: () => onSelect(o.id), onInfo: (a) => o.onInfo?.(a), onMenu: o.onMenu });
  const markedLastUsed = !selected && !!o.lastUsed;
  return (
    <div className="dk-pl-src-wrap" data-selected={selected || undefined} data-last-used={markedLastUsed ? "" : undefined} data-ready={o.ready}>
      <button type="button" role="radio" aria-checked={selected} disabled={o.disabled} className="dk-pl-src-row" title={o.note} onClick={() => onSelect(o.id)} {...(o.onInfo ? press : {})}>
        <span className="dk-pl-src-lead" aria-hidden>{selected ? <IconCheck size={17} stroke={2.3} /> : markedLastUsed ? <LastUsed size={16} /> : o.ready === "yes" ? <Instant size={15} fill="currentColor" strokeWidth={0} /> : null}</span>
        <span className="dk-pl-src-text">
          {markedLastUsed && <span className="dk-pl-src-overline">{o.lastUsed}</span>}
          <span className="dk-pl-src-label">{o.label}</span>
          {o.detail && <span className="dk-pl-src-detail">{o.detail}</span>}
        </span>
        {o.badge && <span className="dk-pl-src-badge" data-tone={o.badge.tone}>{o.badge.icon ?? o.badge.text}</span>}
      </button>
      {o.onInfo && (
        <Tip content={t("player.sources.infoAria")} side="left">
          <button type="button" className="dk-pl-src-info" aria-label={t("player.sources.infoAria")} onPointerDown={(e) => e.stopPropagation()} onClick={(e) => { e.stopPropagation(); o.onInfo?.(e.currentTarget.previousElementSibling as HTMLElement); }}><Info size={18} /></button>
        </Tip>
      )}
    </div>
  );
});

function DeskBookmarksSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const tr = useT();
  const currentTime = useMediaTime(p.media, (t) => Math.floor(t.current));
  const duration = useMediaTime(p.media, (t) => (Number.isFinite(t.duration) && t.duration > 0 ? Math.floor(t.duration) : 0));
  const getCurrentTime = useCallback(() => p.media?.currentTime ?? 0, [p.media]);

  return (
    <DeskSheet open={open} side="right" kind="bookmarks" label={tr("player.bookmarks.sheetTitle")} media={p.media} instant={p.instant} onClose={p.onClose}>
      {() => (
        <div className="dk-pl-sheet-bm-wrap">
          <BookmarksPopover
            className="dk-pl-bm-popover"
            videoId={p.videoId ?? p.playing}
            currentTime={currentTime}
            getCurrentTime={getCurrentTime}
            duration={duration}
            abLoop={p.abLoop ?? EMPTY_AB_LOOP}
            onSetA={p.onSetAbA ?? NOOP}
            onSetB={p.onSetAbB ?? NOOP}
            onClearLoop={p.onClearAbLoop ?? NOOP}
            onSeek={(t) => p.onSeekTo?.(t)}
            onBookmarkAdded={p.onBookmarkAdded}
          />
        </div>
      )}
    </DeskSheet>
  );
}

function DeskChaptersSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const tr = useT();
  const scrollRef = useRef<HTMLDivElement>(null);
  const seekingOwnRef = useRef(false);
  const [picked, setPicked] = useState<{ id: string; time: number } | null>(null);
  const duration = useMediaTime(p.media, (t) => (Number.isFinite(t.duration) && t.duration > 0 ? Math.floor(t.duration) : 0));
  const items = useMemo(
    () => buildChapterList(p.chapters ?? EMPTY_CHAPTERS, duration, p.segments),
    [p.chapters, duration, p.segments, tr],
  );
  const options = useMemo(
    () => items.map((ch) => ({ id: ch.id, label: ch.title, detail: formatChapterDetail(ch) })),
    [items],
  );
  const activeId = useMediaTime(p.media, (t) => resolveActiveChapterId(items, t.current, picked));

  useEffect(() => {
    if (!open) setPicked(null);
  }, [open]);

  // Clear the keyframe-snap hold immediately if the viewer seeks externally (scrubber, hotkeys, etc.).
  useEffect(() => {
    const media = p.media;
    if (!media) return;
    const onSeeking = () => {
      if (!seekingOwnRef.current) setPicked(null);
    };
    media.addEventListener("seeking", onSeeking);
    return () => media.removeEventListener("seeking", onSeeking);
  }, [p.media]);

  useLayoutEffect(() => {
    if (!open) return;
    const list = scrollRef.current;
    const checked = list?.querySelector<HTMLElement>('[aria-checked="true"]');
    if (list && checked) {
      list.scrollTop = Math.max(0, checked.offsetTop - list.clientHeight / 2 + checked.offsetHeight / 2);
    }
  }, [open]);

  const onSelect = useCallback(
    (id: string) => {
      const ch = items.find((item) => item.id === id);
      if (!ch) return;
      setPicked({ id: ch.id, time: ch.time });
      seekingOwnRef.current = true;
      try {
        (p.onSeekChapter ?? p.onSeekTo)?.(ch.time);
      } finally {
        seekingOwnRef.current = false;
      }
    },
    [items, p.onSeekChapter, p.onSeekTo],
  );

  return (
    <DeskSheet open={open} side="right" kind="chapters" label={tr("player.chapters.title")} media={p.media} instant={p.instant} onClose={p.onClose}>
      {() => (
        <>
          <div className="dk-pl-drawer-head"><h2 className="dk-pl-drawer-title">{tr("player.chapters.title")}</h2></div>
          <div ref={scrollRef} className="dk-pl-ep-scroll" data-nav-scroll="center" data-nav-group>
            <TrackRadioList
              className="dk-pl-simple-list"
              label={tr("player.chapters.title")}
              options={options}
              value={activeId}
              onSelect={onSelect}
              empty={tr("player.chapters.empty")}
            />
          </div>
        </>
      )}
    </DeskSheet>
  );
}

function DeskPictureSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const t = useT();
  return (
    <DeskSheet open={open} side="right" kind="picture" label={t("player.menu.pictureAdjustments")} media={p.media} instant={p.instant} onClose={p.onClose}>
      {() => (
        <>
          <div className="dk-pl-drawer-head"><h2 className="dk-pl-drawer-title">{t("player.menu.pictureAdjustments")}</h2></div>
          <div className="dk-pl-ep-scroll dk-pl-picture-scroll" data-nav-scroll="center" data-nav-group>
            <VideoAdjustSettings
              value={p.videoAdjust ?? DEFAULT_VIDEO_ADJUST}
              onChange={p.onVideoAdjustChange ?? NOOP}
              remember={p.videoAdjustRemember}
              onRememberChange={p.onVideoAdjustRememberChange}
            />
          </div>
        </>
      )}
    </DeskSheet>
  );
}

export const DeskPlayerSheets = memo(function DeskPlayerSheets(p: DeskPlayerSheetsProps) {
  const tr = useT();
  const { media, options, instant, onClose } = p;
  // Mount ONLY the active (or briefly exiting) sheet so closed sheets allocate zero hooks, arrays, or JSX.
  const [kept, setKept] = useState<DeskSheetKind | null>(options);
  if (options && kept !== options) {
    setKept(options);
  }
  useEffect(() => {
    if (options || !kept) return;
    const t = window.setTimeout(() => setKept(null), instant ? 0 : EXIT_MS);
    return () => window.clearTimeout(t);
  }, [options, kept, instant]);

  const sleepOptions = useMemo(
    () => SLEEP_CHOICES.map((c) => ({ id: c.id, label: sleepChoiceLabel(c.id, p.type === "series") })),
    [p.type, tr],
  );

  const active = options ?? kept;
  if (!active) return null;

  switch (active) {
    case "speed":
      return <DeskSpeedSheet p={p} open={options === "speed"} />;
    case "sleep":
      return (
        <DeskSheet open={options === "sleep"} side="right" kind="sleep" label={tr("player.menu.sleepTimer")} media={media} instant={instant} onClose={onClose}>
          {() => (
            <>
              <div className="dk-pl-drawer-head"><h2 className="dk-pl-drawer-title">{tr("player.menu.sleepTimer")}</h2></div>
              <div className="dk-pl-ep-scroll" data-nav-scroll="center" data-nav-group>
                <TrackRadioList
                  className="dk-pl-simple-list"
                  label={tr("player.menu.sleepTimer")}
                  options={sleepOptions}
                  value={p.sleepChoice}
                  onSelect={(id) => { p.onSleepChoice(id as SleepChoice); onClose(); }}
                />
              </div>
            </>
          )}
        </DeskSheet>
      );
    case "tracks":
      return <DeskTracksSheet p={p} open={options === "tracks"} />;
    case "episodes":
      return <DeskEpisodesSheet p={p} open={options === "episodes"} />;
    case "sources":
      return <DeskSourcesSheet p={p} open={options === "sources"} />;
    case "party":
      return p.canParty ? (
        <DeskSheet open={options === "party"} side="right" kind="party" label={tr("social.watchParty")} media={media} instant={instant} onClose={onClose}>
          {() => (
            <>
              <div className="dk-pl-drawer-head"><h2 className="dk-pl-drawer-title">{tr("social.watchParty")}</h2></div>
              <div className="dk-pl-ep-scroll" data-nav-scroll="center" data-nav-group>{p.partyPanel}</div>
            </>
          )}
        </DeskSheet>
      ) : null;
    case "bookmarks":
      return <DeskBookmarksSheet p={p} open={options === "bookmarks"} />;
    case "chapters":
      return <DeskChaptersSheet p={p} open={options === "chapters"} />;
    case "picture":
      return <DeskPictureSheet p={p} open={options === "picture"} />;
  }
});
