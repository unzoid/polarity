import { storeLocal } from "../lib/errors";
import { useSyncExternalStore } from "react";
import { appWindow, inShell, isDesktop, isTvDevice } from "../lib/platform";

/**
 * TV mode: the whole app goes fullscreen with a 10-foot interface driven by
 * arrow keys, a remote or a game controller. Remembered across launches, like
 * Big Picture's "start in Big Picture" — leave it from the TV menu.
 */
const KEY = "polar.tvMode";

/**
 * On a TV it is on at every start, whatever was stored: the desktop interface needs a pointer, and a remote has
 * none. Leaving it there lasts until the app closes.
 */
export const startsInTvMode = (stored: string | null, tvDevice: boolean) => tvDevice || stored === "1";

/**
 * Where TV mode exists: a computer (plugged into a TV) and a TV. A phone or tablet has neither the
 * remote nor the screen for it, so nothing there offers it or starts in it (#141).
 */
export const tvModeAvailable = isDesktop || isTvDevice;

let on = tvModeAvailable && startsInTvMode(typeof localStorage !== "undefined" ? localStorage.getItem(KEY) : null, isTvDevice);
const listeners = new Set<() => void>();

function apply() {
  if (typeof document === "undefined") return;
  // Root attribute: TV type scale and cursor rules reach portalled UI too.
  if (on) document.documentElement.dataset.tv = "true";
  else delete document.documentElement.dataset.tv;
}
apply();
if (on && inShell) void appWindow.setFullscreen(true).catch(() => {});

/**
 * Something inside the page going fullscreen and back takes the window out of
 * fullscreen with it. TV mode is always fullscreen, so put it back.
 */
if (inShell && typeof document !== "undefined") {
  const reassert = async () => {
    if (!on) return;
    try {
      if ((await appWindow.isMinimized()) || (await appWindow.isFullscreen())) return;
      if (on) await appWindow.setFullscreen(true);
    } catch {
      /* ignore window state errors while transitioning */
    }
  };
  document.addEventListener("fullscreenchange", () => {
    if (document.fullscreenElement) return;
    // The window settles a moment after the element leaves fullscreen.
    for (const ms of [60, 300]) window.setTimeout(() => void reassert(), ms);
  });
}

export function setTvMode(next: boolean) {
  if (next === on || (next && !tvModeAvailable)) return;
  on = next;
  storeLocal(KEY, next ? "1" : "0");
  apply();
  if (inShell) void appWindow.setFullscreen(next).catch(() => {});
  listeners.forEach((l) => l());
}

export const isTvMode = () => on;

export function useTvMode() {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => on,
  );
}
