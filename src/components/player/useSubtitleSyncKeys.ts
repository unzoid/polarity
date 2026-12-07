import { useCallback, useEffect, useRef, useState } from "react";
import {
  REPEATABLE_QUICK_COMMANDS,
  formatPercentSeek,
  formatPlaybackSpeed,
  formatSubDelay,
  parseQuickPlayerKey,
  percentSeekTarget,
  stepPlaybackSpeed,
  stepSubDelay,
  type QuickPlayerCommand,
} from "../../lib/playback/quickAdjust";
import { actionFor, isSettingsOpen } from "../../lib/settings";
import { isTvMode } from "../../tv/tvMode";
import type { PlayerOsdMessage } from "./PlayerOsdPill";
import { BLOCKED_DIALOG_ANCESTORS, hasOpenPlayerBlockingDialog } from "./usePlayerKeyboard";

const IGNORED_ANCESTORS =
  "[aria-haspopup=listbox], [role=listbox], .srcf-popover, [role=menu], .party-link-confirm, .source-info, .tv-source-menu";

function isEditableTarget(target: EventTarget | null): boolean {
  if (!target || !(target instanceof Element)) return false;
  if (
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement
  ) {
    return true;
  }
  if (target instanceof HTMLElement && target.isContentEditable) return true;
  if (target.closest("[contenteditable='true'], [contenteditable='']")) return true;
  return false;
}

export interface UseSubtitleSyncKeysOptions {
  /** Whether hotkeys are currently active. Defaults to `true`. */
  enabled?: boolean;
  /** Current playback speed (e.g. `1`, `1.25`). */
  speed: number;
  onSpeedChange?: (nextSpeed: number) => void;
  /** Current subtitle delay in seconds (e.g. `0`, `0.15`, `-0.05`). */
  subDelay: number;
  onSubDelayChange?: (nextDelay: number) => void;
  /** Current media duration in seconds (required for `0`–`9` percentage seek). */
  duration?: number;
  onSeek?: (seconds: number) => void;
  /** Toggles the `?` keyboard shortcuts cheat sheet overlay. */
  onToggleShortcuts?: () => void;
  /** Optional episode / chapter quick-jump callbacks (`Shift+N`, `Shift+P`, `PageUp`, `PageDown`). */
  onNextEpisode?: () => void;
  onPrevEpisode?: () => void;
  onNextChapter?: () => void;
  onPrevChapter?: () => void;
  /** Optional override for TV mode detection (defaults to `isTvMode()`). */
  tvMode?: boolean;
  /** Called after a quick key is handled. */
  onHandled?: (command: QuickPlayerCommand) => void;
}

export interface UseSubtitleSyncKeysResult {
  osd: PlayerOsdMessage | null;
  showOsd: (payload: Omit<PlayerOsdMessage, "id">) => void;
  clearOsd: () => void;
}

/**
 * Connects player quick-adjust hotkeys (`[`, `]`, `Backspace`, `g`, `h`, `0`–`9`, `?`,
 * `Shift+N`, `Shift+P`, `PageUp`, `PageDown`) to playback callbacks and manages transient
 * `PlayerOsdPill` feedback state cleanly.
 */
export function useSubtitleSyncKeys(options: UseSubtitleSyncKeysOptions): UseSubtitleSyncKeysResult {
  const { enabled = true } = options;
  const [osd, setOsd] = useState<PlayerOsdMessage | null>(null);
  const seqRef = useRef(0);
  const latest = useRef(options);
  latest.current = options;

  const showOsd = useCallback((payload: Omit<PlayerOsdMessage, "id">) => {
    seqRef.current += 1;
    setOsd({ ...payload, id: seqRef.current });
  }, []);

  const clearOsd = useCallback(() => {
    setOsd(null);
  }, []);

  useEffect(() => {
    if (!enabled) return;

    const showSubDelayOsd = (delay: number) => {
      const formatted = formatSubDelay(delay);
      const action =
        delay !== 0
          ? {
              label: "Reset",
              ariaLabel: "Reset subtitle delay",
              onClick: () => {
                latest.current.subDelay = 0;
                latest.current.onSubDelayChange?.(0);
                showOsd({ label: "Subtitle delay", detail: formatSubDelay(0), kind: "subDelay" });
              },
            }
          : undefined;
      showOsd({ label: "Subtitle delay", detail: formatted, kind: "subDelay", action });
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || isSettingsOpen()) return;
      if (isEditableTarget(e.target)) return;
      const target = e.target instanceof Element ? e.target : null;
      if (target?.closest?.(IGNORED_ANCESTORS)) return;
      if (target?.closest?.(BLOCKED_DIALOG_ANCESTORS) || hasOpenPlayerBlockingDialog()) return;

      const cur = latest.current;
      const cmd = parseQuickPlayerKey(e, {
        isTvMode: cur.tvMode ?? isTvMode(),
        currentSpeed: cur.speed,
      });
      if (!cmd) return;

      // Respect any user-customized player keybind on bare keys (skip Shift combos since
      // comboOf() intentionally strips Shift on 1-char keys, which would match `n`/`p`).
      if (!e.shiftKey && cmd.type !== "toggleShortcuts" && actionFor(e, "player")) return;

      if (e.repeat && !REPEATABLE_QUICK_COMMANDS.has(cmd.type)) {
        e.preventDefault();
        return;
      }

      let handled = false;

      switch (cmd.type) {
        case "speedStep": {
          if (!cur.onSpeedChange) break;
          const next = stepPlaybackSpeed(cur.speed, cmd.delta);
          if (next !== cur.speed) {
            cur.speed = next;
            cur.onSpeedChange(next);
          }
          showOsd({ label: "Speed", detail: formatPlaybackSpeed(next), kind: "speed" });
          handled = true;
          break;
        }
        case "speedReset": {
          if (!cur.onSpeedChange) break;
          cur.speed = 1;
          cur.onSpeedChange(1);
          showOsd({ label: "Speed", detail: formatPlaybackSpeed(1), kind: "speed" });
          handled = true;
          break;
        }
        case "subDelay": {
          if (!cur.onSubDelayChange) break;
          const next = stepSubDelay(cur.subDelay, cmd.delta);
          if (next !== cur.subDelay) {
            cur.subDelay = next;
            cur.onSubDelayChange(next);
          }
          showSubDelayOsd(next);
          handled = true;
          break;
        }
        case "percentSeek": {
          if (!cur.onSeek) break;
          const targetSeconds = percentSeekTarget(cmd.digit, cur.duration ?? 0);
          if (targetSeconds === null) break;
          cur.onSeek(targetSeconds);
          showOsd({ label: formatPercentSeek(cmd.digit, targetSeconds), kind: "seek" });
          handled = true;
          break;
        }
        case "toggleShortcuts": {
          if (!cur.onToggleShortcuts) break;
          cur.onToggleShortcuts();
          handled = true;
          break;
        }
        case "nextEpisode": {
          if (!cur.onNextEpisode) break;
          cur.onNextEpisode();
          handled = true;
          break;
        }
        case "prevEpisode": {
          if (!cur.onPrevEpisode) break;
          cur.onPrevEpisode();
          handled = true;
          break;
        }
        case "nextChapter": {
          if (!cur.onNextChapter) break;
          cur.onNextChapter();
          handled = true;
          break;
        }
        case "prevChapter": {
          if (!cur.onPrevChapter) break;
          cur.onPrevChapter();
          handled = true;
          break;
        }
      }

      if (handled) {
        e.preventDefault();
        cur.onHandled?.(cmd);
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [enabled, showOsd]);

  return { osd, showOsd, clearOsd };
}
