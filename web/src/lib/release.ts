import { createResource, createRoot } from "solid-js";
import { parseRelease, RELEASE_GITHUB_URL, type Platform, type Release } from "../../server/app";
import { detectPlatform, isMobilePlatform, PLATFORM_NAMES, platformCtaName } from "./platform";

export type { Platform, Installer } from "../../server/app";
export { detectPlatform, isMobilePlatform, PLATFORM_NAMES, platformCtaName };

export const RELEASES_PAGE = "https://github.com/unzoid/polarity/releases/latest";
export const DOWNLOAD_PAGE = "/download/";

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

function fetchWithTimeout(url: string, timeoutMs: number, init?: RequestInit): Promise<Response> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  return fetch(url, { ...init, signal: controller.signal }).finally(() => clearTimeout(timer));
}

async function fetchRelease(): Promise<Release | null> {
  const cached = readSessionCache();
  if (cached) return cached;

  try {
    const res = await fetchWithTimeout("/api/release", 5000);
    if (res.ok) {
      const data = (await res.json()) as Release;
      if (data?.version) {
        writeSessionCache(data);
        return data;
      }
    }
  } catch {
    // Fall through to direct GitHub fallback.
  }

  // Fallback directly to GitHub from the visitor's browser if the edge worker is rate-limited.
  try {
    const res = await fetchWithTimeout(RELEASE_GITHUB_URL, 6000, {
      headers: {
        accept: "application/vnd.github+json",
        "x-github-api-version": "2022-11-28",
      },
    });
    if (!res.ok) return null;
    const data = parseRelease(await res.json());
    if (data.version) {
      writeSessionCache(data);
      return data;
    }
  } catch {
    // Both API and direct GitHub unavailable.
  }

  return null;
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

/** The visitor's detected platform (desktop or mobile), or null on unknown systems. */
export const platform = detectPlatform();

/** Best installer for the visitor's platform, if one has shipped. */
export const primaryInstaller = () => (platform ? release()?.platforms[platform][0] : undefined);

/** The day of the newest release, such as "31 December 2026". */
export const released = () => {
  const at = release()?.publishedAt;
  return at && new Date(at).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" });
};

export function formatSize(bytes: number) {
  return `${(bytes / 1024 / 1024).toFixed(0)} MB`;
}
