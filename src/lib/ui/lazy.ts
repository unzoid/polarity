import { createElement, lazy, type ComponentProps, type ComponentType } from "react";
import { isSlowConnection } from "./artSize";

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function lazyNamed<M extends Record<K, ComponentType<any>>, K extends keyof M>(
  load: () => Promise<M>,
  name: K,
): ComponentType<ComponentProps<M[K]>> & { preload: () => Promise<M> } {
  let loading: Promise<M> | undefined;
  let resolved: M[K] | undefined;
  const preload = () =>
    (loading ??= load().then(
      (m) => ((resolved = m[name]), m),
      (err) => { loading = undefined; throw err; },
    ));
  const Lazy = lazy(() => preload().then((m) => ({ default: m[name] })));
  function LazyNamed(props: ComponentProps<M[K]>) {
    return createElement(resolved ?? Lazy, props);
  }
  LazyNamed.displayName = `Lazy(${String(name)})`;
  return Object.assign(LazyNamed, { preload });
}

export function canPreloadChunks(): boolean {
  if (typeof window === "undefined") return false;
  const { protocol, hostname } = window.location;
  if (protocol === "tauri:" || hostname === "tauri.localhost" || hostname === "localhost" || hostname === "127.0.0.1") return true;
  return !isSlowConnection();
}

export function whenIdle(fn: () => void, timeout = 3000) {
  if (typeof window.requestIdleCallback === "function") {
    const id = window.requestIdleCallback(fn, { timeout });
    return () => window.cancelIdleCallback(id);
  }
  const id = window.setTimeout(fn, 1000);
  return () => window.clearTimeout(id);
}
