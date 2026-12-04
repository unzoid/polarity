import { useEffect, useRef, useState, type RefObject } from "react";

export const SCROLLER_SELECTOR = ".ps-scroll, .dk-dlg-content, .scroll, .dk-scroll, .ph-scroll, .ps-content";
export const scrollRoot = (el: Element) => el.closest(SCROLLER_SELECTOR);
type EntryCallback = (entry: IntersectionObserverEntry) => void;
interface PoolEntry { io: IntersectionObserver; targets: Map<Element, Set<EntryCallback>> }

const nullRootPools = new Map<string, PoolEntry>();
const elementRootPools = new WeakMap<Element, Map<string, PoolEntry>>();

export function observeIntersection(el: Element, root: Element | null, rootMargin: string, cb: EntryCallback): () => void {
  if (typeof IntersectionObserver === "undefined") return () => {};
  let byMargin = root ? elementRootPools.get(root) : nullRootPools;
  if (root && !byMargin) elementRootPools.set(root, (byMargin = new Map()));
  let pool = byMargin!.get(rootMargin);
  if (!pool) {
    const targets = new Map<Element, Set<EntryCallback>>();
    const io = new IntersectionObserver((entries) => {
      for (const e of entries) targets.get(e.target)?.forEach((fn) => fn(e));
    }, { root, rootMargin });
    byMargin!.set(rootMargin, (pool = { io, targets }));
  }
  let set = pool.targets.get(el);
  if (!set) { pool.targets.set(el, (set = new Set())); pool.io.observe(el); }
  set.add(cb);
  return () => {
    const cur = pool!.targets.get(el);
    if (!cur) return;
    cur.delete(cb);
    if (cur.size === 0) {
      pool!.targets.delete(el);
      pool!.io.unobserve(el);
      if (pool!.targets.size === 0) { pool!.io.disconnect(); byMargin!.delete(rootMargin); }
    }
  };
}

type ResizeCallback = (entry: ResizeObserverEntry) => void;
const resizeTargets = new Map<Element, Set<ResizeCallback>>();
let sharedResizeObserver: ResizeObserver | null | undefined;

export function observeResize(el: Element, cb: ResizeCallback): () => void {
  if (sharedResizeObserver === undefined) {
    sharedResizeObserver =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver((entries) => {
            for (const entry of entries) {
              const set = resizeTargets.get(entry.target);
              if (set) for (const fn of set) fn(entry);
            }
          });
  }
  if (!sharedResizeObserver) return () => {};
  let set = resizeTargets.get(el);
  if (!set) {
    set = new Set();
    resizeTargets.set(el, set);
    sharedResizeObserver.observe(el);
  }
  set.add(cb);
  return () => {
    const cur = resizeTargets.get(el);
    if (!cur) return;
    cur.delete(cb);
    if (cur.size === 0) {
      resizeTargets.delete(el);
      sharedResizeObserver?.unobserve(el);
    }
  };
}
export function useOffscreenMark(ref: RefObject<Element | null>, active: boolean) {
  useEffect(() => {
    const el = active ? ref.current : null;
    if (!el) return;
    const off = observeIntersection(el, scrollRoot(el), "0px", (e) => el.toggleAttribute("data-offscreen", !e.isIntersecting));
    return () => { off(); el.removeAttribute("data-offscreen"); };
  }, [ref, active]);
}

export function useNearViewport<T extends Element>(eager = false, margin = 700): [RefObject<T | null>, boolean] {
  const ref = useRef<T>(null);
  const [near, setNear] = useState(eager);
  useEffect(() => {
    const el = !near ? ref.current : null;
    if (!el) return;
    return observeIntersection(el, scrollRoot(el), `0px 0px ${margin}px 0px`, (e) => e.isIntersecting && setNear(true));
  }, [near, margin]);
  return [ref, near];
}

export type ViewportPlace = "in" | "near" | "far";

export function useViewportPlace<T extends Element>(onChange?: () => void, margin = 700): [RefObject<T | null>, boolean, RefObject<ViewportPlace>] {
  const ref = useRef<T>(null);
  const place = useRef<ViewportPlace>("far");
  const [near, setNear] = useState(false);
  const changed = useRef(onChange);
  changed.current = onChange;
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    let inView = false, close = false;
    const update = () => {
      const next: ViewportPlace = inView ? "in" : close ? "near" : "far";
      if (close) setNear(true);
      if (next === place.current) return;
      place.current = next;
      changed.current?.();
    };
    const root = scrollRoot(el);
    const offSeen = observeIntersection(el, root, "0px", (e) => ((inView = e.isIntersecting), update()));
    const offAround = observeIntersection(el, root, `${margin}px 0px ${margin}px 0px`, (e) => ((close = e.isIntersecting), update()));
    return () => { offSeen(); offAround(); };
  }, [margin]);
  return [ref, near, place];
}

export type Pager = { hasNextPage: boolean; isFetchingNextPage: boolean; isLoading: boolean; fetchNextPage: () => unknown };

export function useInfiniteSentinel<T extends Element>(pager: Pager | undefined, margin = 1200): RefObject<T | null> {
  const ref = useRef<T>(null);
  const more = pager?.hasNextPage ?? false, busy = pager?.isFetchingNextPage ?? false, fetchNext = pager?.fetchNextPage;
  useEffect(() => {
    const el = ref.current;
    if (!el || !more || busy || !fetchNext) return;
    return observeIntersection(el, scrollRoot(el), `${margin}px`, (e) => e.isIntersecting && fetchNext());
  }, [more, busy, fetchNext, margin]);
  return ref;
}
