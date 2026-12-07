import { useEffect, useRef, useState, type RefObject } from "react";

export const SCROLLER_SELECTOR = ".ps-scroll, .dk-dlg-content, .scroll, .dk-scroll, .ph-scroll, .ps-content";
export const scrollRoot = (el: Element) => el.closest(SCROLLER_SELECTOR);
type EntryCallback = (entry: IntersectionObserverEntry) => void;
interface PoolEntry {
  io: IntersectionObserver;
  targets: Map<Element, Set<EntryCallback>>;
  last: Map<Element, IntersectionObserverEntry>;
}

const nullRootPools = new Map<string, PoolEntry>();
const elementRootPools = new WeakMap<Element, Map<string, PoolEntry>>();

export function observeIntersection(el: Element, root: Element | null, rootMargin: string, cb: EntryCallback): () => void {
  if (typeof IntersectionObserver === "undefined") return () => {};
  let byMargin = root ? elementRootPools.get(root) : nullRootPools;
  if (root && !byMargin) elementRootPools.set(root, (byMargin = new Map()));
  let pool = byMargin!.get(rootMargin);
  if (!pool) {
    const targets = new Map<Element, Set<EntryCallback>>();
    const last = new Map<Element, IntersectionObserverEntry>();
    const io = new IntersectionObserver((entries) => {
      for (const e of entries) {
        last.set(e.target, e);
        targets.get(e.target)?.forEach((fn) => fn(e));
      }
    }, { root, rootMargin });
    byMargin!.set(rootMargin, (pool = { io, targets, last }));
  }
  let set = pool.targets.get(el);
  const existing = !!set;
  if (!set) { pool.targets.set(el, (set = new Set())); pool.io.observe(el); }
  set.add(cb);
  let active = true;
  if (existing) {
    const cached = pool.last.get(el);
    if (cached) {
      queueMicrotask(() => {
        if (active && pool!.last.get(el) === cached && pool!.targets.get(el)?.has(cb)) cb(cached);
      });
    }
  }
  return () => {
    active = false;
    const cur = pool!.targets.get(el);
    if (!cur) return;
    cur.delete(cb);
    if (cur.size === 0) {
      pool!.targets.delete(el);
      pool!.last.delete(el);
      pool!.io.unobserve(el);
      if (pool!.targets.size === 0) { pool!.io.disconnect(); byMargin!.delete(rootMargin); }
    }
  };
}

type ResizeCallback = (entry: ResizeObserverEntry) => void;
const resizeTargets = new Map<Element, Set<ResizeCallback>>();
const resizeLast = new Map<Element, ResizeObserverEntry>();
let sharedResizeObserver: ResizeObserver | null | undefined;

export function observeResize(el: Element, cb: ResizeCallback): () => void {
  if (sharedResizeObserver === undefined) {
    sharedResizeObserver =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver((entries) => {
            for (const entry of entries) {
              resizeLast.set(entry.target, entry);
              const set = resizeTargets.get(entry.target);
              if (set) for (const fn of set) fn(entry);
            }
          });
  }
  if (!sharedResizeObserver) return () => {};
  let set = resizeTargets.get(el);
  const existing = !!set;
  if (!set) {
    set = new Set();
    resizeTargets.set(el, set);
    sharedResizeObserver.observe(el);
  }
  set.add(cb);
  let active = true;
  if (existing) {
    const cached = resizeLast.get(el);
    if (cached) {
      queueMicrotask(() => {
        if (active && resizeLast.get(el) === cached && resizeTargets.get(el)?.has(cb)) cb(cached);
      });
    }
  }
  return () => {
    active = false;
    const cur = resizeTargets.get(el);
    if (!cur) return;
    cur.delete(cb);
    if (cur.size === 0) {
      resizeTargets.delete(el);
      resizeLast.delete(el);
      sharedResizeObserver?.unobserve(el);
      if (resizeTargets.size === 0) {
        sharedResizeObserver?.disconnect();
        sharedResizeObserver = undefined;
      }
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
