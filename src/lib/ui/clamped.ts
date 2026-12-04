import { useEffect, useState } from "react";
import { observeResize } from "./viewport";

/** Whether `el`'s text runs past its box (a line clamp cut it off). Hidden or not laid out: no. */
export function isClamped(el: HTMLElement | null): boolean {
  if (!el) return false;
  return el.scrollHeight > el.clientHeight + 1;
}

type ClampListener = (next: boolean) => void;

const observed = new Map<HTMLElement, Set<ClampListener>>();
const pending = new Set<HTMLElement>();
let flushRaf = 0;
let fontsHooked = false;

/**
 * Single rAF read-then-write queue: reads `scrollHeight`/`clientHeight` for every dirty element
 * together before dispatching React state updates, turning N interleaved forced reflows into 1 pass.
 */
function flushChecks() {
  flushRaf = 0;
  if (!pending.size) return;
  const results: [Set<ClampListener>, boolean][] = [];
  for (const el of pending) {
    const subs = observed.get(el);
    if (!subs?.size || !el.isConnected) continue;
    results.push([subs, isClamped(el)]);
  }
  pending.clear();
  for (const [subs, next] of results) {
    for (const notify of subs) notify(next);
  }
}

function scheduleCheck(el: HTMLElement) {
  pending.add(el);
  if (!flushRaf) flushRaf = requestAnimationFrame(flushChecks);
}

function ensureFontsListener() {
  if (fontsHooked || typeof document === "undefined" || !document.fonts?.ready) return;
  fontsHooked = true;
  void document.fonts.ready.then(() => {
    for (const el of observed.keys()) scheduleCheck(el);
  });
}

/**
 * Whether the text `find` returns is cut off, measured in a batched rAF read queue after layout and
 * again when the box changes size or the fonts arrive (a "More" shows only when there is more).
 * `key` is the text: a new one measures afresh.
 */
export function useClamped(find: () => HTMLElement | null, key: unknown): boolean {
  const [clamped, setClamped] = useState(false);
  useEffect(() => {
    const el = find();
    if (!el) {
      setClamped((prev) => (prev ? false : prev));
      return;
    }
    const notify: ClampListener = (next) => setClamped((prev) => (prev === next ? prev : next));
    let subs = observed.get(el);
    if (!subs) observed.set(el, (subs = new Set()));
    subs.add(notify);
    ensureFontsListener();
    scheduleCheck(el);
    const unobserve = observeResize(el, () => scheduleCheck(el));
    return () => {
      unobserve();
      const cur = observed.get(el);
      if (cur) {
        cur.delete(notify);
        if (cur.size === 0) {
          observed.delete(el);
          pending.delete(el);
        }
      }
    };
    // `find` is new each render; what it finds follows `key`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  return clamped;
}
