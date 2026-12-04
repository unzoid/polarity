import { call, inShell } from "./bridge";
import { os, type Os } from "./device";

export type ScreenBrightness = { available: boolean; read(): Promise<number | null>; set(level: number): void; restore(): void };
export type BrightnessBridge = {
  polarActions?: { postMessage?: (message: string) => void };
  polarDevice?: { brightness?: () => number; setBrightness?: (level: number) => void };
};

const clamp = (n: number) => Math.min(1, Math.max(0, n));
const level = (n: unknown) => (typeof n === "number" && Number.isFinite(n) ? clamp(n) : null);
const none: ScreenBrightness = { available: false, read: () => Promise.resolve(null), set: () => {}, restore: () => {} };

export function brightnessFor(system: Os, shell: boolean, scope: BrightnessBridge): ScreenBrightness {
  if (system === "ios" && shell) {
    return {
      available: true,
      read: () => call<number | null>("player_brightness").then(level, () => null),
      set: (n) => void call<void>("player_set_brightness", { level: clamp(n) }).catch(() => {}),
      restore: () => void call<void>("player_set_brightness", { level: null }).catch(() => {}),
    };
  }
  const device = scope.polarDevice;
  if (system !== "android" || typeof device?.brightness !== "function") return none;
  const send = (n: number | null) => {
    try {
      if (typeof scope.polarActions?.postMessage === "function") scope.polarActions.postMessage(n == null ? "brightness:off" : `brightness:${n.toFixed(3)}`);
      else device.setBrightness?.(n ?? -1);
    } catch {}
  };
  return {
    available: true,
    read: () => { try { return Promise.resolve(level(device.brightness?.())); } catch { return Promise.resolve(null); } },
    set: (n) => send(clamp(n)),
    restore: () => send(null),
  };
}

export const screenBrightness: ScreenBrightness = brightnessFor(os, inShell, globalThis as BrightnessBridge);
