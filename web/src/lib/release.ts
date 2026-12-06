import { createResource, createRoot } from "solid-js";
import type { Platform, Release } from "../../server/app";

export type { Platform, Installer } from "../../server/app";

export const RELEASES_PAGE = "https://github.com/unzoid/polarity/releases/latest";
export const DOWNLOAD_PAGE = "/download/";

export const PLATFORM_NAMES: Record<Platform, string> = {
  windows: "Windows",
  macos: "macOS",
  linux: "Linux",
  android: "Android",
  ios: "iOS",
};

const CACHE_KEY = "polarity:release:v1";
const CACHE_TTL_MS = 5 * 60 * 1000;

function readSessionCache(): Release | null {
  try {
    const raw = sessionStorage.getItem(CACHE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as { at: number; data: Release };
    if (Date.now() - parsed.at < CACHE_TTL_MS && parsed.data?.version) return parsed.data;
  } catch {
    // Ignore storage errors (private mode / quota).
  }
  return null;
}

function writeSessionCache(data: Release) {
  try {
    sessionStorage.setItem(CACHE_KEY, JSON.stringify({ at: Date.now(), data }));
  } catch {
    // Ignore storage errors.
  }
}

async function fetchRelease(): Promise<Release | null> {
  const cached = readSessionCache();
  if (cached) return cached;
  try {
    const res = await fetch("/api/release", { signal: AbortSignal.timeout(5000) });
    if (!res.ok) return null;
    const data = (await res.json()) as Release;
    writeSessionCache(data);
    return data;
  } catch {
    return null;
  }
}

type ReleaseReader = (() => Release | null | undefined) & { readonly loading: boolean };
let resource: ReleaseReader | undefined;
function ensureRelease(): ReleaseReader {
  if (resource) return resource;
  const cached = readSessionCache();
  resource = createRoot(() =>
    cached ? createResource(fetchRelease, { initialValue: cached })[0] : createResource(fetchRelease)[0],
  );
  return resource;
}

// One shared request for every download button on the page, started lazily only on pages that read it.
const readRelease = (() => ensureRelease()()) as ReleaseReader;
Object.defineProperty(readRelease, "loading", { get: () => ensureRelease().loading });
export const release = readRelease;

export function detectPlatform(): Platform | null {
  if (typeof navigator === "undefined") return null;
  const ua = navigator.userAgent;
  if (/Windows/i.test(ua)) return "windows";
  if (/Macintosh|Mac OS X/i.test(ua)) {
    if (/iPhone|iPad|iPod/i.test(ua) || navigator.maxTouchPoints > 1) return null;
    return "macos";
  }
  if (/Linux/i.test(ua) && !/Android/i.test(ua)) return "linux";
  return null;
}

/** The visitor's desktop platform, or null on phones and unknown systems. */
export const platform = detectPlatform();

/** Best installer for the visitor's platform, if one has shipped. */
export const primaryInstaller = () => (platform ? release()?.platforms[platform][0] : undefined);

export function formatSize(bytes: number) {
  return `${(bytes / 1024 / 1024).toFixed(0)} MB`;
}
