import { afterAll, afterEach } from "bun:test";
import timers from "node:timers";

// Work around Bun 1.4.0 Windows bun:test event-loop stall after setImmediate wakeups:
// routing setImmediate through MessageChannel BEFORE happy-dom and React load keeps both
// happy-dom's requestAnimationFrame and React's async act() in the same FIFO queue without
// ever parking libuv on a pending timer.
let closeImmediateChannel: (() => void) | undefined;
if (process.platform === "win32" && typeof MessageChannel !== "undefined") {
  const ch = new MessageChannel();
  const queue = new Map<number, () => void>();
  let nextId = 1;
  let scheduled = false;
  const schedule = () => {
    if (scheduled) return;
    scheduled = true;
    ch.port2.postMessage(null);
  };
  ch.port1.onmessage = () => {
    scheduled = false;
    const ids = [...queue.keys()];
    try {
      for (const id of ids) {
        const fn = queue.get(id);
        if (!fn) continue;
        queue.delete(id);
        fn();
      }
    } finally {
      if (queue.size > 0) schedule();
    }
  };
  class Immediate {
    _id: number;
    constructor(id: number) { this._id = id; }
    ref() { return this; }
    unref() { return this; }
    hasRef() { return true; }
    [Symbol.dispose]() { queue.delete(this._id); }
  }
  const fastSetImmediate = ((fn: (...args: unknown[]) => void, ...args: unknown[]) => {
    const id = nextId++;
    queue.set(id, () => fn(...args));
    schedule();
    return new Immediate(id);
  }) as unknown as typeof setImmediate;
  const fastClearImmediate = ((handle: { _id?: number } | number | undefined) => {
    const id = typeof handle === "number" ? handle : handle?._id;
    if (id !== undefined) queue.delete(id);
  }) as unknown as typeof clearImmediate;
  const t = timers as unknown as { setImmediate: typeof setImmediate; clearImmediate: typeof clearImmediate };
  t.setImmediate = fastSetImmediate;
  t.clearImmediate = fastClearImmediate;
  globalThis.setImmediate = fastSetImmediate;
  globalThis.clearImmediate = fastClearImmediate;
  closeImmediateChannel = () => {
    queue.clear();
    ch.port1.close();
    ch.port2.close();
  };
}

const { GlobalWindow } = await import("happy-dom");

/**
 * A DOM for the component tests in tests/dom (happy-dom). Preloaded by their own
 * run (`bun test --preload ./tests/dom/setup.ts tests/dom`, see package.json), so it is in place before
 * React loads; the other tests run in a separate process without a DOM.
 *
 * Puts happy-dom's `window`, `document`, events and DOM classes on the global object. The runtime keeps
 * its console, timers, fetch and URL.
 */
const win = new GlobalWindow({ url: "http://localhost/", width: 1280, height: 800 });

const KEEP = new Set([
  "constructor",
  "undefined",
  "NaN",
  "Infinity",
  "global",
  "globalThis",
  "console",
  "fetch",
  "Request",
  "Response",
  "Headers",
  "URL",
  "URLSearchParams",
  "setTimeout",
  "clearTimeout",
  "setInterval",
  "clearInterval",
  "setImmediate",
  "clearImmediate",
  "queueMicrotask",
  "crypto",
  "performance",
  "TextEncoder",
  "TextDecoder",
]);

const own = (o: object, key: string) => Object.getOwnPropertyDescriptor(o, key);

/** The window's properties, its own and its classes' (GlobalWindow, Window, BrowserWindow…), nearest first. */
function descriptors() {
  const all = new Map<string, PropertyDescriptor>();
  for (let o: object | null = win; o && o !== Object.prototype; o = Object.getPrototypeOf(o)) {
    for (const key of Object.getOwnPropertyNames(o)) if (!all.has(key)) all.set(key, own(o, key)!);
  }
  return all;
}

for (const [key, desc] of descriptors()) {
  if (KEEP.has(key)) continue;
  if (desc.value !== undefined && desc.value === (globalThis as Record<string, unknown>)[key]) continue;
  if (typeof desc.value === "function" && !/^[A-Z]/.test(key)) desc.value = desc.value.bind(win);
  if (desc.get) {
    const get = desc.get;
    desc.get = () => get.call(win);
  }
  if (desc.set) {
    const set = desc.set;
    desc.set = (v) => set.call(win, v);
  }
  Object.defineProperty(globalThis, key, { ...desc, configurable: true });
}
for (const key of ["window", "self"]) Object.defineProperty(globalThis, key, { value: win, configurable: true, writable: true });

// Route window timer methods through globalThis so jest.useFakeTimers() controls both bare
// setTimeout/setInterval and window.setTimeout/window.setInterval while keeping spyOn(window, ...) working.
Object.defineProperties(win, {
  setTimeout: {
    value: (...args: Parameters<typeof setTimeout>) => globalThis.setTimeout(...args),
    configurable: true,
    writable: true,
  },
  clearTimeout: {
    value: (id?: ReturnType<typeof setTimeout>) => globalThis.clearTimeout(id),
    configurable: true,
    writable: true,
  },
  setInterval: {
    value: (...args: Parameters<typeof setInterval>) => globalThis.setInterval(...args),
    configurable: true,
    writable: true,
  },
  clearInterval: {
    value: (id?: ReturnType<typeof setInterval>) => globalThis.clearInterval(id),
    configurable: true,
    writable: true,
  },
});

// React reads this to know the tests wrap updates in `act`.
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

// motion animates through Web Animations when an element has `animate`; happy-dom's rejects a cancelled
// animation's promise where nothing catches it. Without it motion steps its own animations.
delete (win.Element.prototype as Partial<Element>).animate;

// Load once after globals are installed so afterEach avoids dynamic import overhead on every test.
const [{ unmountRendered }, { resetTitleLogoForTests }, { MotionGlobalConfig }] = await Promise.all([
  import("./render"),
  import("../../src/components/TitleLogo"),
  import("motion/react"),
]);
MotionGlobalConfig.skipAnimations = true;

afterEach(async () => {
  await unmountRendered();
  resetTitleLogoForTests();
  document.body.replaceChildren();
  localStorage.clear();
});

// Nothing happy-dom still has queued (timers, fetches) outlives the run.
afterAll(async () => {
  await win.happyDOM.abort();
  win.close();
  closeImmediateChannel?.();
});
