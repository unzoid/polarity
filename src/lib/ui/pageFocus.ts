import { useEffect, useLayoutEffect } from "react";

const lastFocused = new Map<string, HTMLElement>();
const pageOf = (key: string) => document.querySelector<HTMLElement>(`[data-page-key="${CSS.escape(key)}"]`);

export function usePageFocus(topKey: string | undefined) {
  useEffect(() => {
    const onFocus = (e: FocusEvent) => {
      const page = (e.target as Element | null)?.closest?.<HTMLElement>("[data-page-key]");
      if (page?.dataset.pageKey) lastFocused.set(page.dataset.pageKey, e.target as HTMLElement);
    };
    document.addEventListener("focusin", onFocus);
    return () => document.removeEventListener("focusin", onFocus);
  }, []);

  useLayoutEffect(() => {
    const page = topKey ? pageOf(topKey) : null;
    if (!topKey || !page) return;
    for (const key of lastFocused.keys()) if (!pageOf(key)) lastFocused.delete(key);
    const active = document.activeElement;
    if ((active && page.contains(active)) || (active && active !== document.body && !active.closest("[data-page-key]"))) return;
    const back = lastFocused.get(topKey);
    if (back?.isConnected && page.contains(back)) back.focus({ preventScroll: true });
    else {
      if (!page.hasAttribute("tabindex")) page.tabIndex = -1;
      page.focus({ preventScroll: true });
    }
  }, [topKey]);
}
