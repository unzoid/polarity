import { useCallback, useEffect, useRef, useSyncExternalStore } from "react";
import { LruSet } from "../lru";

const loaded = new LruSet<string>(2000);
const broken = new LruSet<string>(500);
const listeners = new Map<string, Set<() => void>>();

function settle(set: LruSet<string>, url: string) {
  if (set.has(url)) return;
  set.add(url);
  listeners.get(url)?.forEach((fn) => fn());
}

export const markImageLoaded = (url: string) => settle(loaded, url);
export const markImageBroken = (url: string) => settle(broken, url);
export const imageLoaded = (url: string) => loaded.has(url);
export const imageBroken = (url: string) => broken.has(url);

export function chainSettled(chain: (string | null | undefined)[]) {
  const current = chain.find((u): u is string => !!u && !broken.has(u));
  return !current || loaded.has(current);
}

export function subscribeImages(chain: string[], fn: () => void) {
  for (const u of chain) {
    let set = listeners.get(u);
    if (!set) listeners.set(u, (set = new Set()));
    set.add(fn);
  }
  return () => {
    for (const u of chain) {
      const set = listeners.get(u);
      set?.delete(fn);
      if (set?.size === 0) listeners.delete(u);
    }
  };
}

let watcher: IntersectionObserver | null | undefined;
function seenWatcher() {
  if (watcher === undefined) {
    watcher =
      typeof IntersectionObserver === "undefined"
        ? null
        : new IntersectionObserver((entries) => {
            for (const e of entries) {
              if (!e.isIntersecting) continue;
              e.target.setAttribute("data-art-seen", "");
              watcher!.unobserve(e.target);
            }
          });
  }
  return watcher;
}

const noopSubscribe = () => () => {};
const alwaysTrue = () => true;

export function useArtGate(src?: string | null, fallbacks?: (string | null | undefined)[]) {
  let key = "";
  let single: string | null = null;
  let chain: string[] | null = null;
  if (!fallbacks?.length) {
    if (src) { single = src; key = src; }
  } else {
    const out: string[] = [];
    if (src) out.push(src);
    for (const u of fallbacks) if (u && !out.includes(u)) out.push(u);
    if (out.length === 1) { single = out[0]; key = out[0]; }
    else if (out.length > 1) { chain = out; key = out.join("\n"); }
  }
  const sub = useCallback(
    (fn: () => void) => (key ? subscribeImages(key.includes("\n") ? key.split("\n") : [key], fn) : () => {}),
    [key],
  );
  const ready = useSyncExternalStore(
    key ? sub : noopSubscribe,
    () => (single ? loaded.has(single) || broken.has(single) : chain ? chainSettled(chain) : true),
    alwaysTrue,
  );
  const el = useRef<Element | null>(null);
  useEffect(() => {
    const node = el.current;
    const io = seenWatcher();
    if (!node || ready) return;
    node.removeAttribute("data-art-seen");
    if (!io) return void node.setAttribute("data-art-seen", "");
    io.observe(node);
    return () => io.unobserve(node);
  }, [key, ready]);
  const ref = useCallback((node: Element | null) => { el.current = node; }, []);
  return { ref, "data-art": ready ? ("ready" as const) : ("pending" as const) };
}
