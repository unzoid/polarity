import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";

const mounted = new Set<() => Promise<void>>();

/** Unmounts every root `render` mounted that a test left behind. */
export async function unmountRendered() {
  for (const unmount of [...mounted]) await unmount();
}

/** Renders `node` into a fresh element on the page; `unmount` takes it away again. */
export async function render(node: ReactNode) {
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  let active = true;
  const unmount = async () => {
    if (!active) return;
    active = false;
    mounted.delete(unmount);
    await act(async () => root.unmount());
    container.remove();
  };
  mounted.add(unmount);
  await act(async () => root.render(node));
  return {
    container,
    rerender: (next: ReactNode) => act(async () => root.render(next)),
    unmount,
  };
}

/** Presses a key on `target` (the focused element by default), as a bubbling `keydown`. */
export async function press(key: string, target: EventTarget = document.activeElement ?? document.body) {
  const e = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  await act(async () => void target.dispatchEvent(e));
  return e;
}

/** Clicks `el` inside `act`. */
export const click = (el: Element | null) => act(async () => void (el as HTMLElement).click());

/** Sets a controlled `<input>` value and fires `input` inside `act`. */
export async function typeInput(field: HTMLInputElement, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, value);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

/** The element matching `selector` whose text is `text`. */
export function byText(root: ParentNode, selector: string, text: string): HTMLElement {
  const found = [...root.querySelectorAll<HTMLElement>(selector)].find((el) => el.textContent?.trim() === text);
  if (!found) throw new Error(`no ${selector} reading "${text}"`);
  return found;
}

/** One timer tick inside `act`. */
export const tick = (ms = 0) => act(async () => new Promise((r) => setTimeout(r, ms)));

/** Flushes `rounds` timer ticks inside `act`, or polls until `until()` is truthy (after at least 4 ticks). */
export async function settle(roundsOrUntil: number | (() => unknown) = 5, ms = 10) {
  if (typeof roundsOrUntil === "function") {
    for (let i = 0; i < 300; i++) {
      await tick(ms);
      if (i >= 4 && roundsOrUntil()) return;
    }
    return;
  }
  for (let i = 0; i < roundsOrUntil; i++) await tick(ms);
}

/** Polls inside `act` until `cond()` is truthy (up to `max` rounds of `ms` ms). */
export async function waitFor(cond: () => unknown, max = 300, ms = 10) {
  for (let i = 0; i < max && !cond(); i++) await tick(ms);
}

export const jsonRes = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });

/** In-memory KeyStorage backed by `map`. */
export function memoryKeychain(initial?: Iterable<[string, string]>) {
  const map = new Map<string, string>(initial);
  const storage = {
    getItem: async (k: string) => map.get(k) ?? null,
    setItem: async (k: string, v: string) => void map.set(k, v),
    removeItem: async (k: string) => void map.delete(k),
    peek: (k: string) => map.get(k),
  };
  return { map, storage };
}

/** Stubs `globalThis.fetch` and returns a restore callback. */
export function stubFetch(fn: (url: string, init: RequestInit) => Promise<Response> | Response) {
  const prev = globalThis.fetch;
  globalThis.fetch = fn as unknown as typeof fetch;
  return () => {
    globalThis.fetch = prev;
  };
}

/** Stubs `window.__TAURI_INTERNALS__.invoke` and returns a restore callback. */
export function stubTauriInvoke(invoke: (cmd: string, args?: any) => unknown) {
  const w = window as { __TAURI_INTERNALS__?: unknown };
  const prev = w.__TAURI_INTERNALS__;
  w.__TAURI_INTERNALS__ = { invoke };
  return () => {
    if (prev === undefined) delete w.__TAURI_INTERNALS__;
    else w.__TAURI_INTERNALS__ = prev;
  };
}
