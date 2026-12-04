import { useEffect, useRef } from "react";
import { actionFor, type Action } from "../../lib/settings";
import { dismissTop } from "../../lib/ui";
import { focusEl, KEY_DIRS, move, navigables } from "../../tv/spatial";
import { isTvMode } from "../../tv/tvMode";

const REPEATABLE_ACTIONS: ReadonlySet<Action | "escape"> = new Set(["seekBack", "seekForward", "volumeUp", "volumeDown", "frameBack", "frameForward"]);
const PROMPT_ZONES = ".next-up, .skip-button, .rating-prompt, .player-status, .sleep-prompt, .sleep-ended";
const CHROME_ZONES = ".player-bottom, .player-top, .player-center, .player-yt-bar, .dk-pl-top, .dk-pl-bottom, .dk-pl-center";

const isBack = (e: KeyboardEvent) => e.key === "Escape" || (isTvMode() && (e.key === "Backspace" || e.key === "GoBack" || e.key === "BrowserBack"));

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
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLSelectElement) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest?.("[aria-haspopup=listbox], [role=listbox], .srcf-popover, [role=menu], .party-link-confirm")) return;
      if ((e.key === " " || e.key === "Enter") && target?.closest?.(".dk-pl-sheet-layer")) return;
      if (target?.closest?.(".source-info, .tv-source-menu")) {
        if (isBack(e) && e.key !== "Escape" && dismissTop()) e.preventDefault();
        return;
      }
      if (isBack(e) && e.key !== "Escape" && dismissTop()) { e.preventDefault(); return; }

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
