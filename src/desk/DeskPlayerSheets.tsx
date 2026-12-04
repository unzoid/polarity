import { Fragment, memo, useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode, type RefObject } from "react";
import { DownloadButton } from "../components/DownloadButton";
import { Info, Instant } from "../components/icons";
import { Img } from "../components/Img";
import { isMpv, type MediaLike } from "../components/player/mpvMedia";
import type { OptionItem } from "../components/player/OptionsOverlay";
import { VideoBackdrop } from "../components/player/VideoBackdrop";
import { SourceFilterBar } from "../components/SourceFilters";
import { useSourceRowPress } from "../components/SourceInfo";
import { StillPlaceholder } from "../components/StillPlaceholder";
import { Tip } from "../components/ui/Tooltip";
import { airLabel, formatRemaining, shortRuntime } from "../lib/format";
import { episodeState, watchedFraction } from "../lib/library";
import { os } from "../lib/platform";
import type { useSourceFilters } from "../lib/playback";
import { SLEEP_CHOICES, type SleepChoice } from "../lib/playback/sleepTimer";
import type { ContentType, Meta, Progress, SubtitleStyle, Video } from "../lib/types";
import { useLayer } from "../lib/ui";
import { playSound } from "../tv/sounds";
import { focusEl, KEY_DIRS, move, navigables, nearest } from "../tv/spatial";
import { useTvMode } from "../tv/tvMode";
import { IconPlayRing } from "../phone/icons";
import {
  IconCheck,
  IconPlayerClose,
  IconShuffle,
  IconTune,
} from "./DeskPlayerIcons";
import { DeskSoundSettings, DeskSubtitleStyle } from "./DeskSubtitleStyle";
import { SeasonChooser, type SeasonOption } from "./SeasonChooser";

export type DeskSheetKind = "speed" | "sleep" | "tracks" | "episodes" | "sources" | "party";

const EXIT_MS = 180;
const INITIAL_SOURCES = 32;
const SOURCES_STEP = 32;
const EP_WINDOW_THRESHOLD = 24;
const EP_WINDOW_OVERSCAN = 8;
const EP_ESTIMATE_ROW_H = 156;
const EP_ESTIMATE_GAP = 24;
// Thumbnail-resolution canvas sizes: blurred once in 2D canvas and GPU-upscaled to cover the sheet
// with zero full-res CSS blur or backdrop-filter overhead.
const FROST_SIZE = {
  top: [144, 72] as const,
  right: [72, 144] as const,
  bottom: [144, 36] as const,
};
const SLEEP_CHOICES_SERIES = SLEEP_CHOICES;
const SLEEP_CHOICES_OTHER = SLEEP_CHOICES.map((c) => (c.id === "episode" ? { ...c, label: "When this video ends" } : c));

/**
 * A rounded rectangle with Apple-style corner smoothing (Figma's "corner smoothing"): each corner is a true
 * circular arc of radius `r`, joined to its two edges by curves that ease the curvature in over a longer stretch
 * instead of the arc meeting the edge abruptly. `smoothing` (0–1) shortens the arc to 90°·(1 − smoothing) and
 * spreads each join over (1 + smoothing)·r of the edge. Along an edge too short for that (half the edge is the
 * most a corner may take), that side's smoothing is cut back to fit, as Figma does, while the other side keeps its
 * own: a capsule (r = half the height) keeps half-circle ends and smooths only into its long flat edges.
 */
function smoothRect(w: number, h: number, r: number, smoothing: number, steps = 24): string {
  r = Math.min(r, w / 2, h / 2);
  // One corner's way from its top edge to its right edge, as distances in from those edges (dx from the right, dy
  // down from the top); the other three corners are this one mirrored.
  const join = (budget: number): [number, number][] => {
    const s = Math.max(0, Math.min(smoothing, budget / r - 1));
    const p = Math.min((1 + s) * r, budget);
    const f = (Math.PI / 4) * s;
    // Where the arc begins and its tangent there, which meets the edge at P2 (r·tan(f/2) back from the arc).
    const p3: [number, number] = [r - r * Math.sin(f), r - r * Math.cos(f)];
    const p2x = p3[0] + r * Math.tan(f / 2) * Math.cos(f);
    const b = (p - p2x) / 3;
    const p0: [number, number] = [p, 0];
    const p1: [number, number] = [p - 2 * b, 0];
    const p2: [number, number] = [p2x, 0];
    const out: [number, number][] = [];
    for (let i = 0; i <= steps; i++) {
      const t = i / steps;
      const u = 1 - t;
      const k = [u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t];
      out.push([
        k[0] * p0[0] + k[1] * p1[0] + k[2] * p2[0] + k[3] * p3[0],
        k[0] * p0[1] + k[1] * p1[1] + k[2] * p2[1] + k[3] * p3[1],
      ]);
    }
    return out;
  };
  const along = join(w / 2);
  const down = join(h / 2);
  const f0 = Math.atan2(r - along[steps][0], r - along[steps][1]);
  const f1 = Math.PI / 2 - Math.atan2(r - down[steps][0], r - down[steps][1]);
  const arc: [number, number][] = [];
  for (let i = 1; i < steps; i++) {
    const a = f0 + (f1 - f0) * (i / steps);
    arc.push([r - r * Math.sin(a), r - r * Math.cos(a)]);
  }
  const corner = [...along, ...arc, ...down.map(([x, y]) => [y, x] as [number, number]).reverse()];
  const pts = [
    ...corner.map(([dx, dy]) => [w - dx, dy]),
    ...corner.map(([dx, dy]) => [w - dx, h - dy]).reverse(),
    ...corner.map(([dx, dy]) => [dx, h - dy]),
    ...corner.map(([dx, dy]) => [dx, dy]).reverse(),
  ];
  return `M${pts.map(([x, y]) => `${+x.toFixed(2)} ${+y.toFixed(2)}`).join("L")}Z`;
}

/**
 * The speed slider's thumb, as Netflix draws theirs: a capsule 1.52 times as wide as it is tall, its ends true
 * half-circles, with 60% corner smoothing carrying them into the flat top and bottom.
 */
const THUMB_W = 29;
const THUMB_H = 19;
const THUMB_PATH = smoothRect(THUMB_W, THUMB_H, THUMB_H / 2, 0.6);

/**
 * Shared edge-sheet shell for the desk Netflix player:
 * - "bottom": Speed slider bar (IMG_3254)
 * - "top": Audio & Subtitles sheet (IMG_3253) — bottom controls remain visible beneath it
 * - "right": Episodes drawer (IMG_3252), Sources, Sleep Timer, Watch Party
 *
 * Renders a live cropped frosted video backdrop (VideoBackdrop) so translucent glass matches
 * Netflix's iPad sheets over both mpv and HTML5 video on Windows/macOS.
 * Clicking the dimmed video outside closes the sheet without pausing playback.
 */
function DeskSheet({
  open,
  side,
  kind,
  label,
  media,
  onClose,
  instant = false,
  expanded = false,
  children,
}: {
  open: boolean;
  side: "top" | "bottom" | "right";
  kind: DeskSheetKind;
  label: string;
  media: MediaLike | null;
  onClose: () => void;
  instant?: boolean;
  expanded?: boolean;
  children: ReactNode | (() => ReactNode);
}) {
  const root = useRef<HTMLDivElement>(null);
  const [mounted, setMounted] = useState(open);
  const shown = open || mounted;

  useEffect(() => {
    if (open) {
      setMounted(true);
      return;
    }
    const t = window.setTimeout(() => setMounted(false), instant ? 0 : EXIT_MS);
    return () => window.clearTimeout(t);
  }, [open, instant]);

  useLayer(root, open, onClose, { modal: true });
  const tv = useTvMode();

  // TV: the remote moves through the sheet as through any TV screen (spatial focus, held in the sheet), and it
  // opens on what's chosen now (the episode playing, the subtitle on, the speed) rather than its Close.
  useEffect(() => {
    if (!tv || !open) return;
    const frame = requestAnimationFrame(() => {
      const el = root.current;
      if (!el) return;
      const active = document.activeElement;
      if (active instanceof HTMLElement && active !== el && el.contains(active)) return;
      const chosen = el.querySelector<HTMLElement>('[role="slider"], [aria-checked="true"], [aria-current="true"]');
      const target =
        (chosen && (chosen.matches("button, [tabindex]") ? chosen : chosen.querySelector<HTMLElement>("button, [tabindex]"))) ??
        navigables(el).find((n) => !n.classList.contains("dk-pl-sheet-close"));
      if (target) focusEl(target, false);
    });
    const onKey = (e: globalThis.KeyboardEvent) => {
      const dir = KEY_DIRS[e.key];
      const t = e.target as HTMLElement | null;
      if (!dir || !root.current || !t) return;
      // The season chooser's list opens beside the sheet (portalled): the arrows walk its seasons.
      const list = t.closest<HTMLElement>('[role="listbox"]');
      if (!list && !root.current.contains(t)) return;
      // Sliders keep their arrows.
      if (t.closest('[role="slider"], input[type="range"]')) return;
      e.preventDefault();
      e.stopPropagation();
      if (list) {
        const next = nearest(t, navigables(list), dir);
        if (next) focusEl(next);
        return playSound(next ? "move" : "edge");
      }
      playSound(move(dir) ? "move" : "edge");
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [tv, open]);

  // Space and Enter inside a sheet are its rows' own: the player's keyboard leaves them be (usePlayerKeyboard), so
  // they never toggle playback underneath, while the rows still hear them (a TV source row's held OK opens its menu).

  if (!shown) return null;

  return (
    <div
      ref={root}
      className="dk-pl-sheet-layer"
      data-side={side}
      data-kind={kind}
      data-open={open}
      data-instant={instant || undefined}
      data-expanded={expanded || undefined}
      role="dialog"
      aria-modal="true"
      aria-label={label}
      tabIndex={-1}
      data-layer=""
      data-nav-scope={tv ? "" : undefined}
      onPointerDown={(e) => {
        if (e.target === e.currentTarget && e.button === 0) {
          e.stopPropagation();
          onClose();
        }
      }}
      onClick={(e) => e.stopPropagation()}
    >
      <div className="dk-pl-sheet" data-side={side} data-kind={kind}>
        {media && !(os === "android" && isMpv(media)) && (
          <VideoBackdrop
            media={media}
            className="dk-pl-frost"
            crop
            fade
            cropSize={FROST_SIZE[side]}
            cropFilter="blur(10px) saturate(92%)"
          />
        )}
        <Tip content="Close" shortcut="Esc" side="bottom">
          <button type="button" className="dk-pl-sheet-close" onClick={onClose} aria-label="Close">
            <IconPlayerClose size={side === "bottom" ? 19 : 21} stroke={1.75} />
          </button>
        </Tip>
        {typeof children === "function" ? children() : children}
      </div>
    </div>
  );
}

/**
 * Playback Speed bottom sheet (IMG_3254): compact dark bottom bar, NO heading, thin horizontal track with crisp
 * white fill and white horizontal pill thumb, speed stops labelled underneath with "Normal" stacked under "1x".
 */
function DeskSpeedSheet({
  open,
  instant,
  media,
  speeds,
  value,
  onChange,
  label,
  onClose,
}: {
  open: boolean;
  instant: boolean;
  media: MediaLike | null;
  speeds: number[];
  value: number;
  onChange: (v: number) => void;
  label: (v: number) => string;
  onClose: () => void;
}) {
  const track = useRef<HTMLDivElement>(null);
  const trackRectRef = useRef<DOMRect | null>(null);
  const at = Math.max(0, speeds.indexOf(value));
  const last = speeds.length - 1;
  const frac = last ? at / last : 0;

  const pick = (clientX: number) => {
    const r = trackRectRef.current ?? track.current?.getBoundingClientRect();
    if (!r || r.width <= 0) return;
    const i = Math.round(Math.max(0, Math.min(1, (clientX - r.left) / r.width)) * last);
    if (speeds[i] !== value) onChange(speeds[i]);
  };

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || (e.pointerType === "touch" && !e.isPrimary)) return;
    trackRectRef.current = track.current?.getBoundingClientRect() ?? null;
    e.currentTarget.setPointerCapture(e.pointerId);
    e.currentTarget.dataset.drag = "";
    pick(e.clientX);
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    if (e.currentTarget.hasPointerCapture(e.pointerId)) pick(e.clientX);
  };
  const onPointerUp = (e: PointerEvent<HTMLDivElement>) => {
    trackRectRef.current = null;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      delete e.currentTarget.dataset.drag;
    }
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const to =
      e.key === "ArrowLeft" || e.key === "ArrowDown"
        ? at - 1
        : e.key === "ArrowRight" || e.key === "ArrowUp"
          ? at + 1
          : e.key === "Home"
            ? 0
            : e.key === "End"
              ? last
              : null;
    if (to === null) return;
    e.preventDefault();
    e.stopPropagation();
    const i = Math.max(0, Math.min(last, to));
    if (i !== at) onChange(speeds[i]);
  };

  // A frame later: the sheet (useLayer) notes where focus was first, so closing it gives focus back to Speed.
  useEffect(() => {
    if (!open) return;
    const frame = requestAnimationFrame(() => track.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [open]);

  return (
    <DeskSheet open={open} side="bottom" kind="speed" label="Playback Speed" media={media} instant={instant} onClose={onClose}>
      {() => (
      <div className="dk-pl-speed">
        <div
          ref={track}
          className="dk-pl-speed-track"
          role="slider"
          tabIndex={0}
          aria-label="Playback speed"
          aria-valuemin={speeds[0]}
          aria-valuemax={speeds[last]}
          aria-valuenow={value}
          aria-valuetext={label(value)}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
          onKeyDown={onKeyDown}
        >
          <span className="dk-pl-speed-rail" aria-hidden>
            <span className="dk-pl-speed-fill" style={{ transform: `scaleX(${frac})` }} />
          </span>
          <span className="dk-pl-speed-rider" style={{ transform: `translate3d(${frac * 100}%, 0, 0)` }} aria-hidden>
            <svg className="dk-pl-speed-thumb" width={THUMB_W} height={THUMB_H} viewBox={`0 0 ${THUMB_W} ${THUMB_H}`}>
              <path className="dk-pl-speed-thumb-ring" d={THUMB_PATH} />
              <path className="dk-pl-speed-thumb-fill" d={THUMB_PATH} />
            </svg>
          </span>
        </div>
        <div className="dk-pl-speed-stops" role="radiogroup" aria-label="Playback speed choices">
          {speeds.map((s, i) => {
            const selected = i === at;
            const pos = last ? (i / last) * 100 : 0;
            return (
              <button
                key={s}
                type="button"
                role="radio"
                aria-checked={selected}
                className="dk-pl-speed-stop"
                style={{ left: `${pos}%` }}
                onClick={() => onChange(s)}
              >
                <span className="dk-pl-speed-val tabular">{s}x</span>
                {s === 1 && <span className="dk-pl-speed-norm">Normal</span>}
              </button>
            );
          })}
        </div>
      </div>
      )}
    </DeskSheet>
  );
}

/**
 * Audio & Subtitles top sheet (IMG_3253): full-width top sheet (~52% height) with bottom player controls
 * remaining visible underneath. Pure typography + crisp checkmarks (no white pill slabs). Audio and Subtitle
 * settings open cleanly in-place inside the same top sheet so the live video & real subtitles stay unobstructed
 * below (never duplicating subtitles).
 */
function DeskTracksSheet({
  open,
  instant,
  media,
  onClose,
  audioOptions,
  audioValue,
  onSelectAudio,
  canAudioSettings,
  audioSettingsOpen,
  onToggleAudioSettings,
  audioDelay,
  onAudioDelay,
  subOptions,
  subValue,
  onSelectSub,
  subsLoading,
  subSettingsOpen,
  onToggleSubSettings,
  subStyle,
  onSubStyleChange,
  subDelay,
  onSubDelay,
  onStepLine,
  secondSubtitles,
  onSecondSubtitlesChange,
  secondSubValue,
  onSelectSecondSub,
  canPosition,
}: {
  open: boolean;
  instant: boolean;
  media: MediaLike | null;
  onClose: () => void;
  audioOptions: OptionItem[];
  audioValue?: string;
  onSelectAudio: (id: string) => void;
  canAudioSettings: boolean;
  audioSettingsOpen: boolean;
  onToggleAudioSettings: () => void;
  audioDelay: number;
  onAudioDelay: (seconds: number) => void;
  subOptions: OptionItem[];
  subValue?: string;
  onSelectSub: (id: string) => void;
  subsLoading: boolean;
  subSettingsOpen: boolean;
  onToggleSubSettings: () => void;
  subStyle: SubtitleStyle;
  onSubStyleChange: (patch: Partial<SubtitleStyle>) => void;
  subDelay: number;
  onSubDelay: (seconds: number) => void;
  onStepLine?: (by: 1 | -1) => void;
  secondSubtitles: boolean;
  onSecondSubtitlesChange?: (on: boolean) => void;
  secondSubValue?: string;
  onSelectSecondSub?: (id: string) => void;
  canPosition: boolean;
}) {
  const audioListRef = useRef<HTMLDivElement>(null);
  const subListRef = useRef<HTMLDivElement>(null);
  const secondListRef = useRef<HTMLDivElement>(null);
  const prevState = useRef<{ open: boolean; sub: boolean; audio: boolean }>({ open, sub: subSettingsOpen, audio: audioSettingsOpen });
  const subTurnRef = useRef<"in" | "back" | undefined>(undefined);
  const audioTurnRef = useRef<"in" | "back" | undefined>(undefined);
  if (!open) {
    subTurnRef.current = undefined;
    audioTurnRef.current = undefined;
  } else if (prevState.current.open) {
    if (prevState.current.sub !== subSettingsOpen) subTurnRef.current = subSettingsOpen ? "in" : "back";
    if (prevState.current.audio !== audioSettingsOpen) audioTurnRef.current = audioSettingsOpen ? "in" : "back";
  }
  prevState.current = { open, sub: subSettingsOpen, audio: audioSettingsOpen };
  const subTurn = subTurnRef.current;
  const audioTurn = audioTurnRef.current;

  useLayoutEffect(() => {
    if (!open) return;
    for (const ref of [audioListRef, subListRef, secondListRef]) {
      const list = ref.current;
      const checked = list?.querySelector<HTMLElement>('[aria-checked="true"]');
      if (list && checked) {
        list.scrollTop = Math.max(0, checked.offsetTop - list.clientHeight / 2 + checked.offsetHeight / 2);
      }
    }
  }, [open, audioSettingsOpen, subSettingsOpen]);

  const showSecond = secondSubtitles && !!onSelectSecondSub && !subSettingsOpen;
  const cols = subSettingsOpen ? 1 : showSecond ? 3 : 2;

  return (
    <DeskSheet
      open={open}
      side="top"
      kind="tracks"
      label="Audio & Subtitles"
      media={media}
      instant={instant}
      expanded={subSettingsOpen}
      onClose={onClose}
    >
      {() => (
      <div
        key={subSettingsOpen ? "sub-style" : "tracks"}
        className="dk-pl-tracks"
        data-cols={cols}
        data-sub-settings={subSettingsOpen || undefined}
        data-turn={subTurn}
      >
        {!subSettingsOpen && (
          <section className="dk-pl-tracks-col">
            <div className="dk-pl-tracks-head">
              <h2 className="dk-pl-tracks-title">Audio</h2>
              {canAudioSettings && (
                <Tip content={audioSettingsOpen ? "Back to audio tracks" : "Audio settings"} side="top">
                  <button
                    type="button"
                    className="dk-pl-tune-btn"
                    aria-pressed={audioSettingsOpen}
                    aria-label="Audio settings"
                    onClick={onToggleAudioSettings}
                  >
                    <IconTune size={16} />
                    <span>{audioSettingsOpen ? "Tracks" : "Sound"}</span>
                  </button>
                </Tip>
              )}
            </div>
            {audioSettingsOpen ? (
              <div key="audio-settings" className="dk-pl-tracks-scroll dk-pl-settings-body dk-pl-pane" data-turn={audioTurn}>
                <DeskSoundSettings delay={audioDelay} onDelay={onAudioDelay} />
              </div>
            ) : (
              <div key="audio-list" ref={audioListRef} className="dk-pl-tracks-scroll dk-pl-pane" data-turn={audioTurn} role="radiogroup" aria-label="Audio">
                {audioOptions.map((o) => {
                  const selected = o.id === audioValue;
                  return (
                    <button
                      key={o.id}
                      type="button"
                      role="radio"
                      aria-checked={selected}
                      disabled={o.disabled}
                      className="dk-pl-track-row"
                      onClick={() => onSelectAudio(o.id)}
                    >
                      <span className="dk-pl-track-check" aria-hidden>
                        {selected && <IconCheck size={18} stroke={2.2} />}
                      </span>
                      <span className="dk-pl-track-text">
                        <span className="dk-pl-track-label">{o.label}</span>
                        {o.detail && <span className="dk-pl-track-detail">{o.detail}</span>}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </section>
        )}

        <section className="dk-pl-tracks-col" data-wide={subSettingsOpen || undefined}>
          <div className="dk-pl-tracks-head">
            <h2 className="dk-pl-tracks-title">{subSettingsOpen ? "Subtitle Style" : "Subtitles"}</h2>
            <Tip content={subSettingsOpen ? "Back to subtitles" : "Subtitle style & delay"} side="top">
              <button
                type="button"
                className="dk-pl-tune-btn"
                aria-pressed={subSettingsOpen}
                aria-label="Subtitle settings"
                onClick={onToggleSubSettings}
              >
                <IconTune size={16} />
                <span>{subSettingsOpen ? "Tracks" : "Style"}</span>
              </button>
            </Tip>
          </div>
          {subSettingsOpen ? (
            <div className="dk-pl-tracks-scroll dk-pl-settings-body">
              <DeskSubtitleStyle
                style={subStyle}
                onChange={onSubStyleChange}
                delay={subDelay}
                onDelay={onSubDelay}
                onStepLine={onStepLine}
                second={onSecondSubtitlesChange ? { on: secondSubtitles, onChange: onSecondSubtitlesChange } : undefined}
                canPosition={canPosition}
              />
            </div>
          ) : (
            <div ref={subListRef} className="dk-pl-tracks-scroll" data-nav-scroll="center" data-nav-group role="radiogroup" aria-label="Subtitles">
              {subOptions.length === 0 && subsLoading && <p className="dk-pl-empty">Loading…</p>}
              {subOptions.map((o) => {
                const selected = o.id === subValue;
                return (
                  <Fragment key={o.id}>
                    {o.heading && <p className="dk-pl-group-heading">{o.heading}</p>}
                    <button
                      type="button"
                      role="radio"
                      aria-checked={selected}
                      disabled={o.disabled}
                      className="dk-pl-track-row"
                      onClick={() => onSelectSub(o.id)}
                    >
                      <span className="dk-pl-track-check" aria-hidden>
                        {selected && <IconCheck size={18} stroke={2.2} />}
                      </span>
                      <span className="dk-pl-track-text">
                        <span className="dk-pl-track-label">{o.label}</span>
                        {o.detail && <span className="dk-pl-track-detail">{o.detail}</span>}
                      </span>
                    </button>
                  </Fragment>
                );
              })}
            </div>
          )}
        </section>

        {showSecond && (
          <section className="dk-pl-tracks-col">
            <div className="dk-pl-tracks-head">
              <h2 className="dk-pl-tracks-title">Second Subtitles</h2>
            </div>
            <div ref={secondListRef} className="dk-pl-tracks-scroll" data-nav-scroll="center" data-nav-group role="radiogroup" aria-label="Second Subtitles">
              {subOptions.map((o) => {
                const selected = o.id === secondSubValue;
                return (
                  <button
                    key={o.id}
                    type="button"
                    role="radio"
                    aria-checked={selected}
                    disabled={o.disabled}
                    className="dk-pl-track-row"
                    onClick={() => onSelectSecondSub?.(o.id)}
                  >
                    <span className="dk-pl-track-check" aria-hidden>
                      {selected && <IconCheck size={18} stroke={2.2} />}
                    </span>
                    <span className="dk-pl-track-text">
                      <span className="dk-pl-track-label">{o.label}</span>
                      {o.detail && <span className="dk-pl-track-detail">{o.detail}</span>}
                    </span>
                  </button>
                );
              })}
            </div>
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
  const [range, setRange] = useState(initialRange);
  const metricsRef = useRef({ rowH: EP_ESTIMATE_ROW_H, gap: EP_ESTIMATE_GAP });
  const prevKeyRef = useRef(`${count}:${resetKey ?? ""}`);
  const curKey = `${count}:${resetKey ?? ""}`;
  if (prevKeyRef.current !== curKey) {
    prevKeyRef.current = curKey;
    const next = initialRange();
    if (range.start !== next.start || range.end !== next.end) setRange(next);
  }

  useEffect(() => {
    if (!active) return;
    const scroller = scrollerRef.current;
    const list = listRef.current;
    if (!scroller || !list) return;

    const calibrate = () => {
      const rows = list.querySelectorAll<HTMLElement>(":scope > :not([data-spacer])");
      if (rows.length >= 2) {
        let sum = 0;
        const n = Math.min(rows.length, 10);
        for (let i = 0; i < n; i++) sum += rows[i].offsetHeight;
        const avg = sum / n;
        const cs = getComputedStyle(list);
        const gap = parseFloat(cs.rowGap || cs.gap) || EP_ESTIMATE_GAP;
        if (avg > 40) metricsRef.current = { rowH: avg, gap };
      }
    };
    calibrate();

    let raf = 0;
    const compute = () => {
      raf = 0;
      const { rowH, gap } = metricsRef.current;
      const stride = Math.max(40, rowH + gap);
      const visStart = Math.floor(scroller.scrollTop / stride);
      const visCount = Math.ceil((scroller.clientHeight || 600) / stride);
      const nextStart = Math.max(0, visStart - EP_WINDOW_OVERSCAN);
      const nextEnd = Math.min(count, visStart + visCount + EP_WINDOW_OVERSCAN);
      setRange((prev) => {
        if (prev.start === nextStart && prev.end === nextEnd) return prev;
        if (
          nextStart > 0 &&
          nextEnd < count &&
          Math.abs(prev.start - nextStart) < 2 &&
          Math.abs(prev.end - nextEnd) < 2
        ) {
          return prev;
        }
        return { start: nextStart, end: nextEnd };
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
  }, [active, count, scrollerRef, listRef, resetKey]);

  if (!active) return { active: false, start: 0, end: count, topPx: 0, bottomPx: 0 };
  const { rowH, gap } = metricsRef.current;
  const stride = rowH + gap;
  const start = Math.min(range.start, count);
  const end = Math.min(range.end, count);
  const topPx = start > 0 ? Math.max(0, Math.round(start * stride - gap)) : 0;
  const bottomPx = end < count ? Math.max(0, Math.round((count - end) * stride - gap)) : 0;
  return { active: true, start, end, topPx, bottomPx };
}

const DeskEpisodeRow = memo(function DeskEpisodeRow({
  video: v,
  progress: p,
  watchedCut,
  current,
  num,
  thumb,
  meta,
  onPick,
}: {
  video: Video;
  progress: Progress | undefined;
  watchedCut: number;
  current: boolean;
  num: number;
  thumb: string | undefined;
  meta: Meta | undefined;
  onPick: (id: string) => void;
}) {
  const { released, openable, fraction, watched, inProgress } = episodeState(v, p, watchedCut);
  const runtime = inProgress && p ? formatRemaining(p.position, p.duration) : shortRuntime(meta?.runtime);
  return (
    <li className="dk-pl-ep-item" aria-current={current || undefined} data-unwatched={!watched || undefined}>
      <div className="dk-pl-ep-top">
        <button
          type="button"
          className="dk-pl-ep-btn"
          disabled={!openable}
          aria-disabled={current || undefined}
          aria-label={`${num}. ${v.title}${current ? ", playing" : ""}`}
          onClick={() => {
            if (current || !openable) return;
            onPick(v.id);
          }}
        >
          <span className="dk-pl-ep-thumb" data-unwatched={!watched || undefined}>
            {thumb ? <Img src={thumb} alt="" loading="lazy" decoding="async" /> : <StillPlaceholder />}
            {!current && openable && (
              <span className="dk-pl-ep-play" aria-hidden>
                <IconPlayRing size={34} />
              </span>
            )}
            {!watched && fraction > 0 && (
              <span className="dk-pl-ep-bar" aria-hidden>
                <span style={{ transform: `scaleX(${fraction})` }} />
              </span>
            )}
          </span>
          <span className="dk-pl-ep-info">
            <span className="dk-pl-ep-title">
              {num}. {v.title?.trim() || `Episode ${v.episode}`}
            </span>
            <span className="dk-pl-ep-meta tabular">{released ? runtime : airLabel(v)}</span>
          </span>
        </button>
        {openable && meta && (
          <DownloadButton item={meta} video={v} className="dk-pl-ep-dl" size={20} />
        )}
      </div>
      {v.overview && <p className="dk-pl-ep-overview">{v.overview}</p>}
    </li>
  );
});

/**
 * Episodes right drawer (IMG_3252): slides in over the right ~42% while main player controls stay visible
 * on the left. Rounded dark Season pill opening Netflix's ListDialog, clean episode rows with 16:9 still,
 * play ring only on non-playing episodes, bold title for current episode, download button on right, synopsis below.
 */
function DeskEpisodesSheet({
  open,
  instant,
  media,
  onClose,
  local,
  meta,
  seasonGroups,
  shownSeason,
  onSeason,
  episodes,
  numbers,
  playing,
  progress,
  still,
  onPlay,
  folderItems,
  shuffling,
  onToggleShuffle,
}: {
  open: boolean;
  instant: boolean;
  media: MediaLike | null;
  onClose: () => void;
  local: boolean;
  meta?: Meta;
  seasonGroups: SeasonOption[];
  shownSeason?: number;
  onSeason: (id: number) => void;
  episodes: Video[];
  numbers?: Map<string, number>;
  playing: string;
  progress: Map<string, Progress>;
  still: (v: Video) => string | undefined;
  onPlay: (id: string) => void;
  folderItems: OptionItem[];
  shuffling: boolean;
  onToggleShuffle: () => void;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  const olRef = useRef<HTMLOListElement>(null);

  const firstEp = episodes[0]?.id;
  const playingIdx = local ? 0 : Math.max(0, episodes.findIndex((v) => v.id === playing));
  // Keep windowing active during the brief exit animation so closing never mounts all episodes on frame 0.
  const win = useDrawerWindow(listRef, olRef, episodes.length, playingIdx, !local, firstEp);

  const handlePickEpisode = useCallback(
    (id: string) => {
      onClose();
      onPlay(id);
    },
    [onClose, onPlay],
  );

  useLayoutEffect(() => {
    if (!open) return;
    const list = listRef.current;
    const active = list?.querySelector<HTMLElement>('[aria-current="true"]');
    if (list && active) {
      list.scrollTop = Math.max(0, active.offsetTop - list.clientHeight / 3);
    } else if (list) {
      list.scrollTop = 0;
    }
  }, [open, firstEp, playing]);

  const seasonLabel = seasonGroups.find((g) => g.id === shownSeason)?.label ?? (shownSeason != null ? `Season ${shownSeason}` : "Episodes");
  const watchedCut = watchedFraction();

  return (
    <DeskSheet open={open} side="right" kind="episodes" label={local ? "In this folder" : "Episodes"} media={media} instant={instant} onClose={onClose}>
      {() => (
      <>
      <div className="dk-pl-drawer-head">
        {local ? (
          <h2 className="dk-pl-drawer-title">In this folder</h2>
        ) : seasonGroups.length > 1 ? (
          <SeasonChooser
            options={seasonGroups}
            value={shownSeason}
            currentLabel={seasonLabel}
            onPick={onSeason}
            triggerClassName="dk-pl-season-pill"
            popupClassName="dk-season-pop dk-season-pop-player"
            resetKey={open}
          />
        ) : (
          <span className="dk-pl-season-pill dk-pl-season-static">{seasonLabel}</span>
        )}
          {!local && (
            <Tip content={shuffling ? "Shuffle is on" : "Shuffle episodes"} side="top">
              <button
                type="button"
                className="dk-pl-head-icon"
                aria-pressed={shuffling}
                aria-label="Shuffle"
                onClick={onToggleShuffle}
              >
                <IconShuffle size={18} />
              </button>
            </Tip>
          )}
        </div>

        <div ref={listRef} className="dk-pl-ep-scroll" data-nav-scroll="center" data-nav-group>
          {local ? (
            <div className="dk-pl-simple-list" role="radiogroup" aria-label="In this folder">
              {folderItems.map((o) => {
                const current = o.id === playing;
                return (
                  <button
                    key={o.id}
                    type="button"
                    role="radio"
                    aria-checked={current}
                    aria-current={current || undefined}
                    className="dk-pl-track-row"
                    onClick={() => {
                      if (current) return;
                      handlePickEpisode(o.id);
                    }}
                  >
                    <span className="dk-pl-track-check" aria-hidden>
                      {current && <IconCheck size={18} stroke={2.2} />}
                    </span>
                    <span className="dk-pl-track-text">
                      <span className="dk-pl-track-label">{o.label}</span>
                      {o.detail && <span className="dk-pl-track-detail">{o.detail}</span>}
                    </span>
                  </button>
                );
              })}
            </div>
          ) : !episodes.length ? (
            <p className="dk-pl-empty">No episodes in this season yet.</p>
          ) : (
            <ol ref={olRef} className="dk-pl-ep-list">
              {win.topPx > 0 && <li aria-hidden="true" data-spacer="" style={{ height: win.topPx, flex: "none" }} />}
              {(win.active ? episodes.slice(win.start, win.end) : episodes).map((v) => (
                <DeskEpisodeRow
                  key={v.id}
                  video={v}
                  progress={progress.get(v.id)}
                  watchedCut={watchedCut}
                  current={v.id === playing}
                  num={numbers?.get(v.id) ?? v.episode}
                  thumb={still(v)}
                  meta={meta}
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

/**
 * Sources right drawer: dark Netflix right sheet matching Episodes, with subtle quality pills, Filters popover,
 * and clean dark checkmark rows (no blinding white selection slab).
 */
function DeskSourcesSheet({
  open,
  instant,
  media,
  onClose,
  sourceFilters,
  hiddenSources,
  options,
  value,
  empty,
  onSelect,
}: {
  open: boolean;
  instant: boolean;
  media: MediaLike | null;
  onClose: () => void;
  sourceFilters: ReturnType<typeof useSourceFilters>;
  hiddenSources: number;
  options: OptionItem[];
  value?: string;
  empty?: string;
  onSelect: (id: string) => void;
}) {
  const selectedIdx = value !== undefined ? options.findIndex((o) => o.id === value) : -1;
  const minVisible = Math.max(INITIAL_SOURCES, selectedIdx >= 0 ? selectedIdx + 8 : 0);
  const [limit, setLimit] = useState(minVisible);
  const listRef = useRef<HTMLDivElement>(null);
  const sentinelRef = useRef<HTMLDivElement>(null);
  // TV: the filters as rows of chips the remote can walk (as TV's own Sources), not a popover.
  const tv = useTvMode();

  useEffect(() => {
    setLimit((prev) => (prev < minVisible ? minVisible : options.length <= INITIAL_SOURCES ? minVisible : prev));
  }, [minVisible, options.length]);

  const shown = options.length > limit ? options.slice(0, limit) : options;
  const remaining = options.length - shown.length;

  useEffect(() => {
    const node = sentinelRef.current;
    if (!open || !node || remaining <= 0 || typeof IntersectionObserver === "undefined") return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) setLimit((n) => Math.min(options.length, n + SOURCES_STEP));
      },
      { root: listRef.current, rootMargin: "220px 0px" },
    );
    io.observe(node);
    return () => io.disconnect();
  }, [open, remaining, options.length, limit]);

  return (
    <DeskSheet open={open} side="right" kind="sources" label="Sources" media={media} instant={instant} onClose={onClose}>
      {() => (
      <>
      <div className="dk-pl-drawer-head dk-pl-sources-head">
        <h2 className="dk-pl-drawer-title">Sources</h2>
        <div className="dk-pl-sources-filters">
          <SourceFilterBar
            f={sourceFilters}
            tv={tv}
            note={hiddenSources > 0 ? `${hiddenSources} more hidden by Settings → Sources` : undefined}
          />
        </div>
      </div>

      <div ref={listRef} className="dk-pl-ep-scroll dk-pl-sources-scroll" data-nav-scroll="center" data-nav-group role="radiogroup" aria-label="Sources">
        {options.length === 0 && empty && <p className="dk-pl-empty">{empty}</p>}
        {shown.map((o) => (
          <Fragment key={o.id}>
            {o.heading && <p className="dk-pl-group-heading">{o.heading}</p>}
            <DeskSourceRow item={o} selected={o.id === value} onSelect={onSelect} />
          </Fragment>
        ))}
        {remaining > 0 && (
          <div ref={sentinelRef} className="dk-pl-show-more">
            <button type="button" onClick={() => setLimit((n) => Math.min(options.length, n + SOURCES_STEP))}>
              Show more ({remaining} left)
            </button>
          </div>
        )}
      </div>
      </>
      )}
    </DeskSheet>
  );
}

const DeskSourceRow = memo(function DeskSourceRow({ item: o, selected, onSelect }: { item: OptionItem; selected: boolean; onSelect: (id: string) => void }) {
  const press = useSourceRowPress({ onPick: () => onSelect(o.id), onInfo: (a) => o.onInfo?.(a), onMenu: o.onMenu });
  return (
    <div className="dk-pl-src-wrap" data-selected={selected || undefined} data-ready={o.ready}>
      <button
        type="button"
        role="radio"
        aria-checked={selected}
        disabled={o.disabled}
        className="dk-pl-src-row"
        title={o.note}
        onClick={() => onSelect(o.id)}
        {...(o.onInfo ? press : {})}
      >
        <span className="dk-pl-src-lead" aria-hidden>
          {selected ? <IconCheck size={17} stroke={2.3} /> : o.ready === "yes" ? <Instant size={15} fill="currentColor" strokeWidth={0} /> : null}
        </span>
        <span className="dk-pl-src-text">
          <span className="dk-pl-src-label">{o.label}</span>
          {o.detail && <span className="dk-pl-src-detail">{o.detail}</span>}
        </span>
        {o.badge && (
          <span className="dk-pl-src-badge" data-tone={o.badge.tone}>
            {o.badge.icon ?? o.badge.text}
          </span>
        )}
      </button>
      {o.onInfo && (
        <Tip content="Source info" side="left">
          <button
            type="button"
            className="dk-pl-src-info"
            aria-label="Source info"
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              const row = e.currentTarget.previousElementSibling as HTMLElement;
              o.onInfo?.(row);
            }}
          >
            <Info size={18} />
          </button>
        </Tip>
      )}
    </div>
  );
});

/** Sleep Timer right sheet: clean Netflix checkmark rows matching Audio & Subtitles. */
function DeskSleepSheet({
  open,
  instant,
  media,
  onClose,
  type,
  choice,
  onSelect,
}: {
  open: boolean;
  instant: boolean;
  media: MediaLike | null;
  onClose: () => void;
  type: ContentType;
  choice: SleepChoice;
  onSelect: (choice: SleepChoice) => void;
}) {
  const choices = type === "series" ? SLEEP_CHOICES_SERIES : SLEEP_CHOICES_OTHER;
  return (
    <DeskSheet open={open} side="right" kind="sleep" label="Sleep Timer" media={media} instant={instant} onClose={onClose}>
      {() => (
      <>
      <div className="dk-pl-drawer-head">
        <h2 className="dk-pl-drawer-title">Sleep Timer</h2>
      </div>
      <div className="dk-pl-ep-scroll" data-nav-scroll="center" data-nav-group>
        <div className="dk-pl-simple-list" role="radiogroup" aria-label="Sleep Timer">
          {choices.map((c) => {
            const selected = c.id === choice;
            return (
              <button
                key={c.id}
                type="button"
                role="radio"
                aria-checked={selected}
                className="dk-pl-track-row"
                onClick={() => {
                  onSelect(c.id as SleepChoice);
                  onClose();
                }}
              >
                <span className="dk-pl-track-check" aria-hidden>
                  {selected && <IconCheck size={18} stroke={2.2} />}
                </span>
                <span className="dk-pl-track-text">
                  <span className="dk-pl-track-label">{c.label}</span>
                </span>
              </button>
            );
          })}
        </div>
      </div>
      </>
      )}
    </DeskSheet>
  );
}

/** Watch Party right drawer: the desk's own panel (DeskParty.tsx) under the drawer's title. */
function DeskPartySheet({
  open,
  instant,
  media,
  onClose,
  panel,
}: {
  open: boolean;
  instant: boolean;
  media: MediaLike | null;
  onClose: () => void;
  panel: ReactNode;
}) {
  return (
    <DeskSheet open={open} side="right" kind="party" label="Watch Party" media={media} instant={instant} onClose={onClose}>
      {() => (
      <>
      <div className="dk-pl-drawer-head">
        <h2 className="dk-pl-drawer-title">Watch Party</h2>
      </div>
      <div className="dk-pl-ep-scroll" data-nav-scroll="center" data-nav-group>{panel}</div>
      </>
      )}
    </DeskSheet>
  );
}

export interface DeskPlayerSheetsProps {
  media: MediaLike | null;
  options: DeskSheetKind | null;
  instant: boolean;
  onClose: () => void;
  // Speed
  speeds: number[];
  rate: number;
  onRate: (r: number) => void;
  speedLabel: (r: number) => string;
  // Sleep
  type: ContentType;
  sleepChoice: SleepChoice;
  onSleepChoice: (c: SleepChoice) => void;
  // Tracks
  audioOptions: OptionItem[];
  audioValue?: string;
  onSelectAudio: (id: string) => void;
  canAudioSettings: boolean;
  audioSettingsOpen: boolean;
  onToggleAudioSettings: () => void;
  audioDelay: number;
  onAudioDelay: (seconds: number) => void;
  subOptions: OptionItem[];
  subValue?: string;
  onSelectSub: (id: string) => void;
  subsLoading: boolean;
  subSettingsOpen: boolean;
  onToggleSubSettings: () => void;
  subStyle: SubtitleStyle;
  onSubStyleChange: (patch: Partial<SubtitleStyle>) => void;
  subDelay: number;
  onSubDelay: (seconds: number) => void;
  onStepLine?: (by: 1 | -1) => void;
  secondSubtitles: boolean;
  onSecondSubtitlesChange?: (on: boolean) => void;
  secondSubValue?: string;
  onSelectSecondSub?: (id: string) => void;
  canPosition: boolean;
  // Episodes
  local: boolean;
  meta?: Meta;
  seasonGroups: SeasonOption[];
  shownSeason?: number;
  onSeason: (id: number) => void;
  episodes: Video[];
  numbers?: Map<string, number>;
  playing: string;
  progress: Map<string, Progress>;
  still: (v: Video) => string | undefined;
  onPlayEpisode: (id: string) => void;
  folderItems: OptionItem[];
  shuffling: boolean;
  onToggleShuffle: () => void;
  // Sources
  sourceFilters: ReturnType<typeof useSourceFilters>;
  hiddenSources: number;
  sourceOptions: OptionItem[];
  currentSource?: string;
  sourcesEmpty?: string;
  onSelectSource: (id: string) => void;
  // Watch Party
  canParty: boolean;
  /** The Watch Party drawer's content (DeskPartyPanel). */
  partyPanel: ReactNode;
}

export const DeskPlayerSheets = memo(function DeskPlayerSheets(props: DeskPlayerSheetsProps) {
  const { media, options, instant, onClose } = props;
  // Mount ONLY the active (or briefly exiting) sheet so closed sheets allocate zero hooks, arrays, or JSX.
  const [kept, setKept] = useState<DeskSheetKind | null>(options);
  if (options && kept !== options) {
    setKept(options);
  }
  useEffect(() => {
    if (options) return;
    if (!kept) return;
    const t = window.setTimeout(() => setKept(null), instant ? 0 : EXIT_MS);
    return () => window.clearTimeout(t);
  }, [options, kept, instant]);

  const active = options ?? kept;
  if (!active) return null;

  switch (active) {
    case "speed":
      return (
        <DeskSpeedSheet
          open={options === "speed"}
          instant={instant}
          media={media}
          speeds={props.speeds}
          value={props.rate}
          onChange={props.onRate}
          label={props.speedLabel}
          onClose={onClose}
        />
      );
    case "sleep":
      return (
        <DeskSleepSheet
          open={options === "sleep"}
          instant={instant}
          media={media}
          type={props.type}
          choice={props.sleepChoice}
          onSelect={props.onSleepChoice}
          onClose={onClose}
        />
      );
    case "tracks":
      return (
        <DeskTracksSheet
          open={options === "tracks"}
          instant={instant}
          media={media}
          onClose={onClose}
          audioOptions={props.audioOptions}
          audioValue={props.audioValue}
          onSelectAudio={props.onSelectAudio}
          canAudioSettings={props.canAudioSettings}
          audioSettingsOpen={props.audioSettingsOpen}
          onToggleAudioSettings={props.onToggleAudioSettings}
          audioDelay={props.audioDelay}
          onAudioDelay={props.onAudioDelay}
          subOptions={props.subOptions}
          subValue={props.subValue}
          onSelectSub={props.onSelectSub}
          subsLoading={props.subsLoading}
          subSettingsOpen={props.subSettingsOpen}
          onToggleSubSettings={props.onToggleSubSettings}
          subStyle={props.subStyle}
          onSubStyleChange={props.onSubStyleChange}
          subDelay={props.subDelay}
          onSubDelay={props.onSubDelay}
          onStepLine={props.onStepLine}
          secondSubtitles={props.secondSubtitles}
          onSecondSubtitlesChange={props.onSecondSubtitlesChange}
          secondSubValue={props.secondSubValue}
          onSelectSecondSub={props.onSelectSecondSub}
          canPosition={props.canPosition}
        />
      );
    case "episodes":
      return (
        <DeskEpisodesSheet
          open={options === "episodes"}
          instant={instant}
          media={media}
          onClose={onClose}
          local={props.local}
          meta={props.meta}
          seasonGroups={props.seasonGroups}
          shownSeason={props.shownSeason}
          onSeason={props.onSeason}
          episodes={props.episodes}
          numbers={props.numbers}
          playing={props.playing}
          progress={props.progress}
          still={props.still}
          onPlay={props.onPlayEpisode}
          folderItems={props.folderItems}
          shuffling={props.shuffling}
          onToggleShuffle={props.onToggleShuffle}
        />
      );
    case "sources":
      return (
        <DeskSourcesSheet
          open={options === "sources"}
          instant={instant}
          media={media}
          onClose={onClose}
          sourceFilters={props.sourceFilters}
          hiddenSources={props.hiddenSources}
          options={props.sourceOptions}
          value={props.currentSource}
          empty={props.sourcesEmpty}
          onSelect={props.onSelectSource}
        />
      );
    case "party":
      return props.canParty ? (
        <DeskPartySheet
          open={options === "party"}
          instant={instant}
          media={media}
          onClose={onClose}
          panel={props.partyPanel}
        />
      ) : null;
  }
});
