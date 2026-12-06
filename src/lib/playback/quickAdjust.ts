import { formatTime } from "../format";

export const MIN_PLAYBACK_SPEED = 0.25;
export const MAX_PLAYBACK_SPEED = 3;
export const SPEED_STEP = 0.25;

export const MIN_SUB_DELAY = -30;
export const MAX_SUB_DELAY = 30;
export const SUB_DELAY_STEP = 0.05;

export type QuickKeyEvent = Pick<KeyboardEvent, "key" | "ctrlKey" | "altKey" | "metaKey" | "shiftKey"> & {
  repeat?: boolean;
  isComposing?: boolean;
};

export type QuickPlayerCommand =
  | { type: "speedStep"; delta: -1 | 1 }
  | { type: "speedReset" }
  | { type: "subDelay"; delta: -1 | 1 }
  | { type: "percentSeek"; digit: number }
  | { type: "toggleShortcuts" }
  | { type: "nextEpisode" }
  | { type: "prevEpisode" }
  | { type: "prevChapter" }
  | { type: "nextChapter" };

export interface ParseQuickKeyOptions {
  /** When true, Backspace acts as the TV back button and will not reset speed. */
  isTvMode?: boolean;
  /** When provided and already 1x, Backspace is left unhandled. */
  currentSpeed?: number;
}

export const REPEATABLE_QUICK_COMMANDS: ReadonlySet<QuickPlayerCommand["type"]> = new Set([
  "speedStep",
  "subDelay",
]);

/** Steps playback speed by `direction * step` (default ±0.25x), clamped to [0.25x, 3x]. */
export function stepPlaybackSpeed(
  current: number,
  direction: -1 | 1,
  step = SPEED_STEP,
  min = MIN_PLAYBACK_SPEED,
  max = MAX_PLAYBACK_SPEED,
): number {
  const base = Number.isFinite(current) && current > 0 ? current : 1;
  const clamped = Math.max(min, Math.min(max, base + direction * step));
  return Math.round(clamped * 100) / 100;
}

/** Formats playback speed cleanly without trailing zeroes (e.g. `1x`, `1.25x`, `1.5x`). */
export function formatPlaybackSpeed(speed: number): string {
  const safe = Number.isFinite(speed) && speed > 0 ? speed : 1;
  const rounded = Math.round(safe * 100) / 100;
  return `${Number(rounded.toFixed(2))}x`;
}

/** Clamps subtitle delay to [-30s, +30s] and eliminates floating-point drift and `-0`. */
export function clampSubDelay(seconds: number, min = MIN_SUB_DELAY, max = MAX_SUB_DELAY): number {
  if (!Number.isFinite(seconds)) return 0;
  const clamped = Math.max(min, Math.min(max, seconds));
  const rounded = Math.round(clamped * 1000) / 1000;
  return rounded === 0 ? 0 : rounded;
}

/** Shifts subtitle delay by `direction * step` (default ±0.05s / ±50ms), clamped and rounded cleanly. */
export function stepSubDelay(current: number, direction: -1 | 1, step = SUB_DELAY_STEP): number {
  const base = Number.isFinite(current) ? current : 0;
  return clampSubDelay(base + direction * step);
}

/** Formats subtitle delay cleanly with explicit sign and two decimals (e.g. `+0.15s`, `-0.05s`, `0.00s`). */
export function formatSubDelay(seconds: number): string {
  const clamped = clampSubDelay(seconds);
  const rounded = Math.round(clamped * 100) / 100;
  if (rounded === 0) return "0.00s";
  return `${rounded > 0 ? "+" : ""}${rounded.toFixed(2)}s`;
}

/** Formats full subtitle delay OSD text (e.g. `Subtitle delay +0.15s`, `Subtitle delay 0.00s`). */
export function formatSubDelayLabel(seconds: number): string {
  return `Subtitle delay ${formatSubDelay(seconds)}`;
}

/** Computes seek target in seconds for digit `0`-`9` (`(digit * 10)%` of duration), or `null` if invalid. */
export function percentSeekTarget(digit: number, duration: number): number | null {
  if (!Number.isInteger(digit) || digit < 0 || digit > 9) return null;
  if (!Number.isFinite(duration) || duration <= 0) return null;
  return (duration * digit) / 10;
}

/** Formats percentage jump OSD text (e.g. `50% · 24:10`). */
export function formatPercentSeek(digit: number, targetSeconds: number): string {
  return `${digit * 10}% · ${formatTime(targetSeconds)}`;
}

/**
 * Parses quick player hotkeys:
 * - `[` / `]` speed step (-0.25x / +0.25x)
 * - `Backspace` reset speed to 1x (skipped in TV back mode or when already 1x)
 * - `g` / `h` subtitle delay nudge (-0.05s / +0.05s)
 * - `0`–`9` percentage seek (0%–90%)
 * - `?` toggle shortcuts cheat sheet
 * - `Shift+N` / `Shift+P` next / previous episode
 * - `PageUp` / `PageDown` previous / next chapter
 */
export function parseQuickPlayerKey(e: QuickKeyEvent, opts: ParseQuickKeyOptions = {}): QuickPlayerCommand | null {
  if (e.isComposing) return null;
  // Allow AltGr (Ctrl+Alt without Meta) for `[` / `]` on European keyboard layouts.
  if (e.ctrlKey && e.altKey && !e.metaKey) {
    if (e.key === "[") return { type: "speedStep", delta: -1 };
    if (e.key === "]") return { type: "speedStep", delta: 1 };
    return null;
  }
  if (e.ctrlKey || e.altKey || e.metaKey) return null;

  if (e.key === "?") return { type: "toggleShortcuts" };

  if (e.shiftKey) {
    const lower = e.key.toLowerCase();
    if (lower === "n") return { type: "nextEpisode" };
    if (lower === "p") return { type: "prevEpisode" };
    return null;
  }

  switch (e.key) {
    case "[":
      return { type: "speedStep", delta: -1 };
    case "]":
      return { type: "speedStep", delta: 1 };
    case "Backspace":
      if (opts.isTvMode) return null;
      if (opts.currentSpeed !== undefined && Math.abs(opts.currentSpeed - 1) < 1e-6) return null;
      return { type: "speedReset" };
    case "g":
      return { type: "subDelay", delta: -1 };
    case "h":
      return { type: "subDelay", delta: 1 };
    case "PageUp":
      return { type: "prevChapter" };
    case "PageDown":
      return { type: "nextChapter" };
    default:
      if (e.key.length === 1 && e.key >= "0" && e.key <= "9") {
        return { type: "percentSeek", digit: e.key.charCodeAt(0) - 48 };
      }
      return null;
  }
}
