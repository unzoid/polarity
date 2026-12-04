import { useEffect, useRef, type RefObject } from "react";
import { useDismiss } from "./dismiss";

const TABBABLE = "a[href],button:not([disabled]),input:not([disabled]):not([type=hidden]),select:not([disabled]),textarea:not([disabled]),iframe,video[controls],[tabindex]:not([tabindex='-1']),[contenteditable='true']";
const PORTALLED_POPUP = "[data-floating-ui-portal], [data-base-ui-portal], .select-positioner, .menu-positioner, .popover-positioner";

export function trapTarget(count: number, index: number, back: boolean, inside: boolean, outside = false): number | null {
  if (outside) return null;
  if (count === 0) return -1;
  if (!inside || index < 0) return back ? count - 1 : 0;
  if (back && index === 0) return count - 1;
  if (!back && index === count - 1) return 0;
  return null;
}

const traps: { root: RefObject<HTMLElement | null> }[] = [];
const visible = (el: HTMLElement) => el.offsetParent !== null || getComputedStyle(el).position === "fixed";

function onTab(e: KeyboardEvent) {
  if (e.key !== "Tab" || e.defaultPrevented) return;
  const root = traps[traps.length - 1]?.root.current;
  if (!root) return;
  const items = [...root.querySelectorAll<HTMLElement>(TABBABLE)].filter(visible);
  const active = document.activeElement;
  const inside = !!active && root.contains(active);
  const outside = !inside && !!active && !!active.closest(PORTALLED_POPUP);
  const target = trapTarget(items.length, active ? items.indexOf(active as HTMLElement) : -1, e.shiftKey, inside, outside);
  if (target === null) return;
  e.preventDefault();
  (target < 0 ? root : items[target]).focus();
}

let installed = false;

export function useLayer(root: RefObject<HTMLElement | null>, open: boolean, onClose: () => void, { modal = true } = {}) {
  useDismiss(open, onClose);
  const opener = useRef<Element | null>(null);
  useEffect(() => {
    if (!open || !modal) return;
    opener.current = document.activeElement;
    const trap = { root };
    traps.push(trap);
    if (!installed && typeof document !== "undefined") {
      installed = true;
      document.addEventListener("keydown", onTab);
    }
    const el = root.current;
    if (el && !el.contains(document.activeElement)) el.focus({ preventScroll: true });
    return () => {
      const i = traps.lastIndexOf(trap);
      if (i >= 0) traps.splice(i, 1);
      const back = opener.current;
      opener.current = null;
      const now = document.activeElement;
      const host = root.current ?? el;
      const dropped = !now || now === document.body || (host?.contains(now) ?? false);
      if (back instanceof HTMLElement && back.isConnected && dropped) back.focus({ preventScroll: true });
    };
  }, [open, modal, root]);
}
