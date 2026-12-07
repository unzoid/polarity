import { useEffect, useRef } from "react";
import { actionFor, isSettingsOpen, type Action } from "../../lib/settings";
import { dismissTop } from "../../lib/ui";
import { focusEl, KEY_DIRS, move, navigables } from "../../tv/spatial";
import { isTvMode } from "../../tv/tvMode";

const REPEATABLE_ACTIONS: ReadonlySet<Action | "escape"> = new Set(["seekBack", "seekForward", "volumeUp", "volumeDown", "frameBack", "frameForward"]);
const PROMPT_ZONES = ".next-up, .skip-button, .rating-prompt, .player-status, .sleep-prompt, .sleep-ended";
const CHROME_ZONES = ".player-bottom, .player-top, .player-center, .player-yt-bar, .dk-pl-top, .dk-pl-bottom, .dk-pl-center";
const OPEN_DIALOG =
  '[role="dialog"]:not([hidden]):not([aria-hidden="true"]):not([data-closed]):not([data-open="false"]):not(.dk-dlg-frame):not(.ps-sheet):not(.options-overlay):not(.source-info):not(.sleep-ended):not(.dk-pl-sheet-layer):not(.bm-popover), ' +
  '[role="alertdialog"]:not([hidden]):not([aria-hidden="true"]):not([data-closed]):not([data-open="false"]):not(.sleep-prompt)';

export const BLOCKED_DIALOG_ANCESTORS =
  "[role=dialog]:not(.sleep-ended):not(.dk-pl-sheet-layer):not(.options-overlay):not(.bm-popover), [role=alertdialog]:not(.sleep-prompt)";

const isBack = (e: KeyboardEvent) => e.key === "Escape" || (isTvMode() && (e.key === "Backspace" || e.key === "GoBack" || e.key === "BrowserBack"));

export function hasOpenPlayerBlockingDialog(): boolean {
  for (const el of document.querySelectorAll(OPEN_DIALOG)) {
    if (el.closest("[inert], [hidden], [aria-hidden='true']")) continue;
    return true;
  }
  return false;
}

export function usePlayerKeyboard(
  enabled: boolean,
  onAction: (action: Action | "escape") => boolean,
  onHandled: (action: Action | "escape") => void,
  onOther?: () => void,
) {
  const latest = useRef({ onAction, onHandled, onOther });
  latest.current = { onAction, onHandled, onOther };

  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || isSettingsOpen()) return;
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLSelectElement) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest?.(".source-info, .tv-source-menu")) {
        if (isBack(e) && dismissTop()) e.preventDefault();
        return;
      }
      if (target?.closest?.("[aria-haspopup=listbox], [role=listbox], .srcf-popover, [role=menu], .party-link-confirm")) return;
      if (target?.closest?.(BLOCKED_DIALOG_ANCESTORS)) return;
      if ((e.key === " " || e.key === "Enter") && target?.closest?.(".dk-pl-sheet-layer, .sleep-ended, .bm-popover")) return;
      if (isBack(e)) {
        if (dismissTop()) { e.preventDefault(); return; }
        if (hasOpenPlayerBlockingDialog()) return;
      }

      const dir = KEY_DIRS[e.key];
      const tv = isTvMode();
      const bareFocus = !target || !(target instanceof Element) || target === document.body || target === document.documentElement || target.classList.contains("player");

      if (dir) {
        const inPrompt = !!target?.closest?.(PROMPT_ZONES);
        const inChrome = !!target?.closest?.(CHROME_ZONES);
        if (inPrompt || inChrome) {
          const player = target?.closest?.(".player");
          const chromeActive = !player || (player.getAttribute("data-chrome") !== "false" && (tv || player.hasAttribute("data-key-focus")));
          if (inPrompt || chromeActive) { e.preventDefault(); move(dir); latest.current.onOther?.(); return; }
        }
        if (tv && bareFocus && dir === "down") {
          const bottom = document.querySelector<HTMLElement>('.player[data-chrome="true"]')?.querySelector<HTMLElement>(".player-bottom, .dk-pl-bottom");
          const first = bottom ? (navigables(bottom.querySelector(".player-actions, .dk-pl-actions") ?? bottom)[0] ?? navigables(bottom)[0]) : null;
          if (first) { e.preventDefault(); focusEl(first); latest.current.onOther?.(); return; }
        }
      }

      if (tv && bareFocus && e.key === "Enter" && latest.current.onAction("playPause")) {
        e.preventDefault();
        latest.current.onHandled("playPause");
        return;
      }

      const action = isBack(e) ? "escape" : actionFor(e, "player");
      if (action && e.repeat && !REPEATABLE_ACTIONS.has(action)) { e.preventDefault(); return; }
      if (action && latest.current.onAction(action)) { e.preventDefault(); latest.current.onHandled(action); }
      else latest.current.onOther?.();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enabled]);
}
