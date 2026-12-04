import { useSyncExternalStore } from "react";
import { storeLocal } from "./errors";
import { storedJson } from "./parse";

export interface Listeners<A extends unknown[] = []> {
  subscribe: (fn: (...args: A) => void) => () => void;
  emit: (...args: A) => void;
  size: () => number;
}

export function createListeners<A extends unknown[] = []>(): Listeners<A> {
  const set = new Set<(...args: A) => void>();
  return {
    subscribe: (fn) => {
      set.add(fn);
      return () => {
        set.delete(fn);
      };
    },
    emit: (...args) => set.forEach((fn) => fn(...args)),
    size: () => set.size,
  };
}

export interface Store<T> {
  get: () => T;
  set: (next: T | ((prev: T) => T)) => T;
  emit: () => void;
  subscribe: (fn: () => void) => () => void;
  use: () => T;
}

export function createStore<T>(initial: T): Store<T> {
  let value = initial;
  const listeners = createListeners();
  const get = () => value;
  const set = (next: T | ((prev: T) => T)) => {
    const resolved = typeof next === "function" ? (next as (prev: T) => T)(value) : next;
    if (Object.is(resolved, value)) return value;
    value = resolved;
    listeners.emit();
    return value;
  };
  return {
    get,
    set,
    emit: listeners.emit,
    subscribe: listeners.subscribe,
    use: () => useSyncExternalStore(listeners.subscribe, get, get),
  };
}

export interface StoredStateOpts<T> {
  parse: (raw: unknown) => T;
  fallback: () => T;
  serialize?: (value: T) => string;
  silent?: boolean;
  lazy?: boolean;
}

export interface StoredState<T> extends Store<T> {
  reset: () => void;
  reload: () => T;
}

function safeLocalStorage(): Storage | undefined {
  try {
    return typeof localStorage === "undefined" ? undefined : localStorage;
  } catch {
    return undefined;
  }
}

export function createStoredState<T>(key: string, opts: StoredStateOpts<T>): StoredState<T> {
  const serialize = opts.serialize ?? JSON.stringify;
  const read = (): T => {
    const raw = storedJson(safeLocalStorage(), key);
    return raw === undefined ? opts.fallback() : opts.parse(raw);
  };
  let loaded = !opts.lazy;
  let value: T = loaded ? read() : (undefined as unknown as T);
  const listeners = createListeners();
  const get = (): T => {
    if (!loaded) {
      value = read();
      loaded = true;
    }
    return value;
  };
  const write = (val: T) => {
    if (opts.silent) {
      try {
        safeLocalStorage()?.setItem(key, serialize(val));
      } catch {
        // Best-effort persistence on this device.
      }
    } else {
      storeLocal(key, serialize(val), safeLocalStorage());
    }
  };
  const set = (next: T | ((prev: T) => T)): T => {
    const cur = get();
    const resolved = typeof next === "function" ? (next as (prev: T) => T)(cur) : next;
    if (Object.is(resolved, cur)) return cur;
    value = resolved;
    loaded = true;
    write(resolved);
    listeners.emit();
    return resolved;
  };
  const reset = () => {
    loaded = false;
    value = opts.fallback();
    try {
      safeLocalStorage()?.removeItem(key);
    } catch {
      // ignore
    }
    listeners.emit();
  };
  const reload = (): T => {
    value = read();
    loaded = true;
    listeners.emit();
    return value;
  };
  return {
    get,
    set,
    emit: listeners.emit,
    reset,
    reload,
    subscribe: listeners.subscribe,
    use: () => useSyncExternalStore(listeners.subscribe, get, get),
  };
}
