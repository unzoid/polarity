export type Os = "windows" | "macos" | "linux" | "android" | "ios";
type Agent = { platform?: string; userAgent: string; maxTouchPoints?: number };
type DeviceBridge = { polarDevice?: { isTv?: () => boolean; onMobileData?: () => boolean; batterySaver?: () => boolean } };

export function detectOs({ platform = "", userAgent, maxTouchPoints = 0 }: Agent): Os {
  if (/Android/i.test(userAgent)) return "android";
  if (/iPhone|iPad|iPod|AppleTV/i.test(userAgent)) return "ios";
  if (/Mac/i.test(platform || userAgent)) return maxTouchPoints > 1 ? "ios" : "macos";
  return /Win/i.test(platform || userAgent) ? "windows" : "linux";
}

export const devPhoneEmulation =
  typeof location !== "undefined" && !!(import.meta as { env?: { DEV?: boolean } }).env?.DEV && new URLSearchParams(location.search).has("phone");

export const os: Os = devPhoneEmulation ? "ios" : typeof navigator === "undefined" ? "linux" : detectOs(navigator);
export const detectIpad = ({ platform = "", userAgent, maxTouchPoints = 0 }: Agent): boolean =>
  /iPad/i.test(userAgent) || (!/iPhone|iPod/i.test(userAgent) && /Mac/i.test(platform || userAgent) && maxTouchPoints > 1);
export const isIpad = typeof navigator !== "undefined" && detectIpad(navigator);
export const osName = { windows: "Windows", macos: "macOS", linux: "Linux", android: "Android", ios: "iOS" }[os];
export const isMac = os === "macos";
export const isDesktop = os === "windows" || os === "macos" || os === "linux";
export const canEmbedOtherSites = (o: Os = os) => o !== "android";
export const MOD = isMac ? "Meta" : "Ctrl";
export const MOD_LABEL = isMac ? "⌘" : "Ctrl";
export const torrentsPlayHere = os !== "ios";

const askDevice = (q: "isTv" | "onMobileData" | "batterySaver", scope: DeviceBridge | undefined): boolean => {
  try { return scope?.polarDevice?.[q]?.() === true; } catch { return false; }
};
const deviceScope = () => (typeof window === "undefined" ? undefined : (window as DeviceBridge));

export const detectTvDevice = (scope: DeviceBridge | undefined): boolean => askDevice("isTv", scope);
export const isTvDevice = detectTvDevice(deviceScope());
export const onMobileData = (scope = deviceScope()): boolean => askDevice("onMobileData", scope);
export const batterySaver = (scope = deviceScope()): boolean => askDevice("batterySaver", scope);
