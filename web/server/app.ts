const REPO = "unzoid/polarity";
export const RELEASES_PAGE = `https://github.com/${REPO}/releases/latest`;
const TTL_MS = 10 * 60 * 1000;
const STALE_TIMEOUT_MS = 3000;
const COLD_TIMEOUT_MS = 5000;
const EDGE_CACHE_CONTROL = "public, max-age=300, s-maxage=600, stale-while-revalidate=3600, stale-if-error=86400";

export type Platform = "windows" | "macos" | "linux" | "android" | "ios";

export type Installer = { label: string; url: string; size: number };

export type Release = {
  version: string;
  publishedAt: string | null;
  notes: string;
  /** Installers per platform, best choice first. Empty until a build ships. */
  platforms: Record<Platform, Installer[]>;
};

type GitHubRelease = {
  tag_name: string;
  published_at: string | null;
  html_url: string;
  assets: { name: string; browser_download_url: string; size: number }[];
};

/**
 * Tauri's bundle names, and CI's Android and iOS preview builds, in the order
 * each platform should offer them.
 */
const KINDS: { platform: Platform; test: RegExp; label: string }[] = [
  { platform: "windows", test: /-setup\.exe$/i, label: "Installer (.exe)" },
  { platform: "windows", test: /\.msi$/i, label: "Windows Installer (.msi)" },
  // Tauri names them "_aarch64.dmg"; CI's release names them "-macOS-arm64.dmg".
  { platform: "macos", test: /[-_](aarch64|arm64)\.dmg$/i, label: "Apple silicon (.dmg)" },
  { platform: "macos", test: /[-_](x64|x86_64)\.dmg$/i, label: "Intel (.dmg)" },
  { platform: "macos", test: /[-_]universal\.dmg$/i, label: "Universal (.dmg)" },
  { platform: "linux", test: /\.AppImage$/i, label: "AppImage" },
  { platform: "linux", test: /\.deb$/i, label: "Debian / Ubuntu (.deb)" },
  { platform: "linux", test: /\.rpm$/i, label: "Fedora / openSUSE (.rpm)" },
  { platform: "android", test: /\.apk$/i, label: "APK (preview)" },
  { platform: "ios", test: /\.ipa$/i, label: "Unsigned IPA (preview)" },
];

function toRelease(gh: GitHubRelease): Release {
  const platforms: Release["platforms"] = { windows: [], macos: [], linux: [], android: [], ios: [] };
  for (const kind of KINDS) {
    for (const asset of gh.assets) {
      if (kind.test.test(asset.name)) {
        platforms[kind.platform].push({ label: kind.label, url: asset.browser_download_url, size: asset.size });
      }
    }
  }
  return { version: gh.tag_name.replace(/^v/, ""), publishedAt: gh.published_at, notes: gh.html_url, platforms };
}

/** A recently closed issue, for the Open source card. Only what the card shows: no author, avatar or body. */
export type ClosedIssue = { number: number; title: string; url: string; closedAt: string; labels: string[] };

type GitHubIssue = {
  number: number;
  title: string;
  html_url: string;
  closed_at: string | null;
  state_reason?: string | null;
  pull_request?: unknown;
  labels: { name: string }[];
};

const ISSUE_COUNT = 6;

export type ApiEnv = {
  GITHUB_TOKEN?: string;
};

export type ApiContext = {
  waitUntil(promise: Promise<unknown>): void;
};

type CacheEntry<T> = {
  at: number;
  data: T;
  body: string;
  etag: string;
  ghEtag: string | null;
};

/** Fast non-cryptographic FNV-1a weak ETag for small JSON payloads. */
function weakEtag(body: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < body.length; i++) {
    h ^= body.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return `W/"${body.length.toString(36)}-${(h >>> 0).toString(36)}"`;
}

type LookupResult<T> = {
  entry: CacheEntry<T> | null;
  stale: boolean;
  refreshPromise?: Promise<CacheEntry<T> | null>;
};

function createCachedResource<T>(
  name: string,
  ghUrl: string,
  parse: (json: unknown) => T,
) {
  let entry: CacheEntry<T> | null = null;
  let inflight: Promise<CacheEntry<T> | null> | null = null;

  function refresh(env?: ApiEnv): Promise<CacheEntry<T> | null> {
    if (inflight) return inflight;
    inflight = (async () => {
      try {
        const headers: Record<string, string> = {
          accept: "application/vnd.github+json",
          "user-agent": "polarity-web",
        };
        if (entry?.ghEtag) headers["if-none-match"] = entry.ghEtag;
        if (env?.GITHUB_TOKEN) headers.authorization = `Bearer ${env.GITHUB_TOKEN}`;

        const res = await fetch(ghUrl, {
          headers,
          signal: AbortSignal.timeout(entry ? STALE_TIMEOUT_MS : COLD_TIMEOUT_MS),
        });

        if (res.status === 304 && entry) {
          entry = { ...entry, at: Date.now() };
          return entry;
        }
        if (!res.ok) throw new Error(`GitHub responded ${res.status}`);

        const data = parse(await res.json());
        const body = JSON.stringify(data);
        entry = {
          at: Date.now(),
          data,
          body,
          etag: weakEtag(body),
          ghEtag: res.headers.get("etag"),
        };
        return entry;
      } catch (error) {
        console.warn(`[${name}] lookup failed:`, error);
        // Serve a stale answer rather than nothing; GitHub rate limits are common.
        return entry;
      } finally {
        inflight = null;
      }
    })();
    return inflight;
  }

  async function get(env?: ApiEnv): Promise<LookupResult<T>> {
    if (entry) {
      if (Date.now() - entry.at >= TTL_MS) {
        return { entry, stale: true, refreshPromise: refresh(env) };
      }
      return { entry, stale: false };
    }
    const fresh = await refresh(env);
    return { entry: fresh, stale: false };
  }

  return { get };
}

const releaseResource = createCachedResource<Release>(
  "release",
  `https://api.github.com/repos/${REPO}/releases/latest`,
  (raw) => toRelease(raw as GitHubRelease),
);

const issuesResource = createCachedResource<ClosedIssue[]>(
  "issues",
  // The issues endpoint also returns pull requests, and can't sort by close time: over-fetch, then filter and sort.
  `https://api.github.com/repos/${REPO}/issues?state=closed&sort=updated&per_page=40`,
  (raw) =>
    (raw as GitHubIssue[])
      // Fixed or done only: not pull requests, and not issues closed as duplicates or won't-fix.
      .filter((i) => !i.pull_request && i.closed_at && (i.state_reason ?? "completed") === "completed")
      .sort((a, b) => Date.parse(b.closed_at!) - Date.parse(a.closed_at!))
      .slice(0, ISSUE_COUNT)
      .map((i) => ({
        number: i.number,
        title: i.title,
        url: i.html_url,
        closedAt: i.closed_at!,
        labels: i.labels.map((l) => l.name),
      })),
);

function getEdgeCache(): Cache | null {
  const g = globalThis as unknown as { caches?: { default?: Cache } };
  return g.caches?.default ?? null;
}

function jsonResponse(body: string, status: number, headers: Record<string, string>, isHead: boolean): Response {
  return new Response(isHead ? null : body, {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      ...headers,
    },
  });
}

function etagMatches(request: Request, etag: string): boolean {
  const inm = request.headers.get("if-none-match");
  if (!inm) return false;
  return inm === "*" || inm.split(",").some((t) => t.trim() === etag);
}

async function serveCached<T>(
  request: Request,
  resource: { get(env?: ApiEnv): Promise<LookupResult<T>> },
  unavailableBody: string,
  ctx?: ApiContext,
  env?: ApiEnv,
): Promise<Response> {
  const isHead = request.method === "HEAD";
  const url = new URL(request.url);
  const edgeCache = getEdgeCache();
  const cacheKey = edgeCache ? new Request(`${url.origin}${url.pathname}`, { method: "GET" }) : null;

  if (edgeCache && cacheKey) {
    const cached = await edgeCache.match(cacheKey);
    if (cached) {
      const cachedEtag = cached.headers.get("etag");
      if (cachedEtag && etagMatches(request, cachedEtag)) {
        return new Response(null, {
          status: 304,
          headers: {
            etag: cachedEtag,
            "cache-control": EDGE_CACHE_CONTROL,
          },
        });
      }
      return isHead ? new Response(null, { status: cached.status, headers: cached.headers }) : cached;
    }
  }

  const { entry, stale, refreshPromise } = await resource.get(env);
  if (!entry) {
    return jsonResponse(
      unavailableBody,
      503,
      { "cache-control": "no-store", "retry-after": "60" },
      isHead,
    );
  }

  const headers = {
    "cache-control": stale ? "public, max-age=60, stale-while-revalidate=300" : EDGE_CACHE_CONTROL,
    etag: entry.etag,
  };

  if (stale && refreshPromise) {
    // Do not write stale data into edgeCache; only populate edgeCache if the background refresh succeeds (200/304).
    const staleAt = entry.at;
    const bg = refreshPromise.then((fresh) => {
      if (fresh && fresh.at !== staleAt && edgeCache && cacheKey) {
        return edgeCache.put(
          cacheKey,
          jsonResponse(fresh.body, 200, { "cache-control": EDGE_CACHE_CONTROL, etag: fresh.etag }, false),
        );
      }
    });
    if (ctx) ctx.waitUntil(bg);
    else void bg;
  } else if (edgeCache && cacheKey) {
    const toStore = jsonResponse(entry.body, 200, { "cache-control": EDGE_CACHE_CONTROL, etag: entry.etag }, false);
    const put = edgeCache.put(cacheKey, toStore);
    if (ctx) ctx.waitUntil(put);
    else void put;
  }

  if (etagMatches(request, entry.etag)) {
    return new Response(null, { status: 304, headers });
  }

  return jsonResponse(entry.body, 200, headers, isHead);
}

const RELEASE_UNAVAILABLE = JSON.stringify({
  error: "Release info is unavailable right now.",
  fallback: RELEASES_PAGE,
});
const ISSUES_UNAVAILABLE = JSON.stringify({
  error: "Issue info is unavailable right now.",
});

export async function handleApi(request: Request, ctx?: ApiContext, env?: ApiEnv): Promise<Response> {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return new Response(null, { status: 405, headers: { allow: "GET, HEAD" } });
  }

  const pathname = new URL(request.url).pathname;
  if (pathname === "/api/release") {
    return serveCached(request, releaseResource, RELEASE_UNAVAILABLE, ctx, env);
  }
  if (pathname === "/api/issues") {
    return serveCached(request, issuesResource, ISSUES_UNAVAILABLE, ctx, env);
  }
  return jsonResponse('{"error":"Not found"}', 404, { "cache-control": "no-store" }, request.method === "HEAD");
}
