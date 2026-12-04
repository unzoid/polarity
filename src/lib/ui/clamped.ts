import { useEffect, useState } from "react";

export const isClamped = (el: HTMLElement | null): boolean => !!el && el.scrollHeight > el.clientHeight + 1;

const listeners = new Map<Element, () => void>();
let sharedRo: ResizeObserver | null | undefined;

function observeResize(el: Element, fn: () => void): () => void {
  if (sharedRo === undefined) {
    sharedRo = typeof ResizeObserver === "undefined" ? null : new ResizeObserver((entries) => {
      for (const e of entries) listeners.get(e.target)?.();
    });
  }
  if (!sharedRo) return () => {};
  listeners.set(el, fn);
  sharedRo.observe(el);
  return () => { listeners.delete(el); sharedRo?.unobserve(el); };
}

export function useClamped(find: () => HTMLElement | null, key: unknown): boolean {
  const [clamped, setClamped] = useState(false);
  useEffect(() => {
    const el = find();
    const check = () => setClamped((prev) => (prev === isClamped(el) ? prev : isClamped(el)));
    check();
    if (!el) return;
    let live = true;
    void document.fonts?.ready.then(() => live && check());
    const off = observeResize(el, check);
    return () => { live = false; off(); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  return clamped;
}
