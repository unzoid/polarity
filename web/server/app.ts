export const REPO = "unzoid/polarity";
export const RELEASES_PAGE = `https://github.com/${REPO}/releases/latest`;
export const RELEASE_GITHUB_URL = `https://api.github.com/repos/${REPO}/releases/latest`;
export const ISSUES_GITHUB_URL = `https://api.github.com/repos/${REPO}/issues?state=closed&sort=updated&per_page=60`;
const TTL_MS = 10 * 60 * 1000;
const STALE_TIMEOUT_MS = 3000;
const COLD_TIMEOUT_MS = 5000;
const EDGE_CACHE_CONTROL = "public, max-age=300, s-maxage=600, stale-while-revalidate=3600, stale-if-error=86400";
const GITHUB_API_VERSION = "2022-11-28";

export type Platform = "windows" | "macos" | "linux" | "android" | "ios";
export type Installer = { label: string; url: string; size: number };
export type Release = { version: string; publishedAt: string | null; notes: string; platforms: Record<Platform, Installer[]> };
export type ClosedIssue = { number: number; title: string; url: string; closedAt: string; labels: string[] };

type GitHubRelease = {
  tag_name?: string;
  published_at?: string | null;
  html_url?: string;
  assets?: { name: string; browser_download_url: string; size: number }[];
};
type GitHubIssue = {
  number: number;
  title: string;
  html_url: string;
  closed_at: string | null;
  state_reason?: string | null;
  pull_request?: unknown;
  labels?: { name: string }[];
};

type CfRequestInit = RequestInit & {
  cf?: {
    cacheTtl?: number;
    cacheEverything?: boolean;
  };
};

const KINDS: { platform: Platform; test: RegExp; label: string }[] = [
  { platform: "windows", test: /-setup\.exe$/i, label: "Installer (.exe)" },
  { platform: "windows", test: /\.msi$/i, label: "MSI (.msi)" },
  { platform: "macos", test: /[-_](aarch64|arm64)\.dmg$/i, label: "Apple Silicon (.dmg)" },
  { platform: "macos", test: /[-_](x64|x86_64)\.dmg$/i, label: "Intel (.dmg)" },
  { platform: "macos", test: /[-_]universal\.dmg$/i, label: "Universal (.dmg)" },
  { platform: "linux", test: /\.AppImage$/i, label: "AppImage" },
  { platform: "linux", test: /\.deb$/i, label: ".deb" },
  { platform: "linux", test: /\.rpm$/i, label: ".rpm" },
  { platform: "android", test: /\.apk$/i, label: "APK" },
  { platform: "ios", test: /\.ipa$/i, label: "Unsigned IPA" },
];

export function parseRelease(raw: unknown): Release {
  const gh = (raw && typeof raw === "object" ? raw : {}) as GitHubRelease;
  const platforms: Release["platforms"] = { windows: [], macos: [], linux: [], android: [], ios: [] };
  const assets = Array.isArray(gh.assets) ? gh.assets : [];
  for (const kind of KINDS) {
    for (const a of assets) {
      if (a && typeof a.name === "string" && kind.test.test(a.name)) {
        platforms[kind.platform].push({
          label: kind.label,
          url: a.browser_download_url,
          size: a.size,
        });
      }
    }
  }
  return {
    version: typeof gh.tag_name === "string" ? gh.tag_name.replace(/^v/, "") : "",
    publishedAt: gh.published_at ?? null,
    notes: typeof gh.html_url === "string" && gh.html_url ? gh.html_url : RELEASES_PAGE,
    platforms,
  };
}

const ISSUE_COUNT = 6;

export function parseClosedIssues(raw: unknown): ClosedIssue[] {
  if (!Array.isArray(raw)) return [];
  return (raw as GitHubIssue[])
    // Fixed or done only: not pull requests, and not issues closed as duplicates or won't-fix.
    .filter((i) => i && !i.pull_request && Boolean(i.closed_at) && (i.state_reason ?? "completed") === "completed")
    .sort((a, b) => Date.parse(b.closed_at!) - Date.parse(a.closed_at!))
    .slice(0, ISSUE_COUNT)
    .map((i) => ({
      number: i.number,
      title: i.title,
      url: i.html_url,
      closedAt: i.closed_at!,
      labels: Array.isArray(i.labels) ? i.labels.map((l) => l.name) : [],
    }));
}

function fetchWithTimeout(url: string, init: CfRequestInit, timeoutMs: number): Promise<Response> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  return fetch(url, { ...init, signal: controller.signal } as RequestInit).finally(() => clearTimeout(timer));
}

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
  isCacheable: (data: T) => boolean = () => true,
) {
  let entry: CacheEntry<T> | null = null;
  let inFlight: Promise<CacheEntry<T> | null> | null = null;

  async function runRefresh(env?: ApiEnv): Promise<CacheEntry<T> | null> {
    try {
      const headers: Record<string, string> = {
        accept: "application/vnd.github+json",
        "user-agent": "polarity-web",
        "x-github-api-version": GITHUB_API_VERSION,
      };
      if (entry?.ghEtag) headers["if-none-match"] = entry.ghEtag;
      if (env?.GITHUB_TOKEN) headers.authorization = `Bearer ${env.GITHUB_TOKEN}`;

      const res = await fetchWithTimeout(
        ghUrl,
        {
          headers,
          cf: { cacheTtl: 600, cacheEverything: true },
        },
        entry ? STALE_TIMEOUT_MS : COLD_TIMEOUT_MS,
      );

      if (res.status === 304 && entry) {
        await res.body?.cancel().catch(() => {});
        entry = { ...entry, at: Date.now() };
        return entry;
      }
      if (!res.ok) {
        await res.body?.cancel().catch(() => {});
        throw new Error(`GitHub responded ${res.status}`);
      }

      const data = parse(await res.json());
      if (!isCacheable(data)) {
        // Never cache empty/invalid payloads over good data or into cold caches.
        return entry;
      }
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
    }
  }

  function refresh(env?: ApiEnv): { promise: Promise<CacheEntry<T> | null>; started: boolean } {
    if (inFlight) return { promise: inFlight, started: false };
    const promise = runRefresh(env).finally(() => {
      if (inFlight === promise) inFlight = null;
    });
    inFlight = promise;
    return { promise, started: true };
  }

  async function get(env?: ApiEnv): Promise<LookupResult<T>> {
    if (entry) {
      if (Date.now() - entry.at >= TTL_MS) {
        const { promise, started } = refresh(env);
        return { entry, stale: true, refreshPromise: started ? promise : undefined };
      }
      return { entry, stale: false };
    }
    const { promise } = refresh(env);
    const fresh = await promise;
    return { entry: fresh, stale: false };
  }

  return { get };
}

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
        await cached.body?.cancel().catch(() => {});
        return new Response(null, {
          status: 304,
          headers: {
            etag: cachedEtag,
            "cache-control": EDGE_CACHE_CONTROL,
          },
        });
      }
      if (isHead) {
        await cached.body?.cancel().catch(() => {});
        return new Response(null, { status: cached.status, headers: cached.headers });
      }
      return cached;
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
  } else if (!stale && edgeCache && cacheKey) {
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

export function createApiHandler() {
  const release = createCachedResource<Release>(
    "release",
    RELEASE_GITHUB_URL,
    parseRelease,
    (r) => Boolean(r.version),
  );
  const issues = createCachedResource<ClosedIssue[]>(
    "issues",
    // The issues endpoint also returns pull requests, and can't sort by close time: over-fetch, then filter and sort.
    ISSUES_GITHUB_URL,
    parseClosedIssues,
    (list) => list.length > 0,
  );

  return async function handle(request: Request, ctx?: ApiContext, env?: ApiEnv): Promise<Response> {
    if (request.method !== "GET" && request.method !== "HEAD") {
      return new Response(null, { status: 405, headers: { allow: "GET, HEAD" } });
    }

    const pathname = new URL(request.url).pathname;
    if (pathname === "/api/release") {
      return serveCached(request, release, RELEASE_UNAVAILABLE, ctx, env);
    }
    if (pathname === "/api/issues") {
      return serveCached(request, issues, ISSUES_UNAVAILABLE, ctx, env);
    }
    return jsonResponse('{"error":"Not found"}', 404, { "cache-control": "no-store" }, request.method === "HEAD");
  };
}

export const handleApi = createApiHandler();
