import type { Platform } from "../../server/app";

export const PLATFORM_NAMES: Record<Platform, string> = {
  windows: "Windows",
  macos: "macOS",
  linux: "Linux",
  android: "Android",
  ios: "iPhone & iPad",
};

export function isMobilePlatform(p: Platform | null | undefined): boolean {
  return p === "ios" || p === "android";
}

/** Short label for primary download buttons (e.g., "Download for iOS", "Download for Android"). */
export function platformCtaName(p: Platform): string {
  return p === "ios" ? "iOS" : PLATFORM_NAMES[p];
}

export function detectPlatform(
  ua?: string,
  maxTouchPoints?: number,
  userAgentDataPlatform?: string,
): Platform | null {
  const useNav = ua === undefined && userAgentDataPlatform === undefined;
  const nav = useNav && typeof navigator !== "undefined" ? navigator : undefined;
  const rawUa = ua ?? nav?.userAgent ?? "";
  const touchPoints = maxTouchPoints ?? (useNav ? (nav?.maxTouchPoints ?? 0) : 0);
  const uad = (
    userAgentDataPlatform ??
    (useNav ? ((nav as { userAgentData?: { platform?: string } } | undefined)?.userAgentData?.platform ?? "") : "")
  ).trim();

  if (uad) {
    if (/^i(?:os|phone|pad|pod)$/i.test(uad)) return "ios";
    if (/^android$/i.test(uad)) return "android";
    if (/^windows$/i.test(uad)) return "windows";
    if (/^macos$/i.test(uad)) return touchPoints > 1 ? "ios" : "macos";
    if (/^(?:linux|chrome os|cros)$/i.test(uad)) return "linux";
  }

  if (/iPhone|iPad|iPod/i.test(rawUa)) return "ios";
  if (/Android/i.test(rawUa)) return "android";
  if (/Windows/i.test(rawUa)) return "windows";
  if (/Macintosh|Mac OS X/i.test(rawUa)) return touchPoints > 1 ? "ios" : "macos";
  if (/Linux|X11|CrOS/i.test(rawUa)) return "linux";
  return null;
}
