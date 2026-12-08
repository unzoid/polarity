import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createApiHandler } from "./app";

const WEB_ROOT = join(import.meta.dir, "..");

describe("WEB-7: anti-clickjacking headers and passkey framing/port guards", () => {
  test("web/public/_headers enforces X-Frame-Options: DENY and CSP frame-ancestors 'none'", () => {
    const headersFile = readFileSync(join(WEB_ROOT, "public/_headers"), "utf8");
    const catchAll = headersFile.slice(headersFile.indexOf("\n/*\n"));
    expect(catchAll).toContain("X-Content-Type-Options: nosniff");
    expect(catchAll).toContain("X-Frame-Options: DENY");
    expect(catchAll).toContain("Content-Security-Policy: frame-ancestors 'none'");
  });

  test("web/passkey/index.html rejects framed windows and ports outside 1024..65535", () => {
    const html = readFileSync(join(WEB_ROOT, "passkey/index.html"), "utf8");
    expect(html).toContain("window.top !== window.self");

    // Extract and test the callback validator logic verbatim against edge-case ports.
    const reMatch = /const CALLBACK_RE = [^;]+;/.exec(html);
    const fnMatch = /function isValidCallback\(url\) \{[\s\S]*?\n        \}/.exec(html);
    expect(reMatch).not.toBeNull();
    expect(fnMatch).not.toBeNull();
    const isValidCallback = new Function(`${reMatch![0]}\n${fnMatch![0]}\nreturn isValidCallback;`)() as (url: unknown) => boolean;

    expect(isValidCallback("http://127.0.0.1:1024/callback")).toBe(true);
    expect(isValidCallback("http://127.0.0.1:54321/callback")).toBe(true);
    expect(isValidCallback("http://127.0.0.1:65535/callback")).toBe(true);

    for (const bad of [
      "http://127.0.0.1:0/callback",
      "http://127.0.0.1:80/callback",
      "http://127.0.0.1:1023/callback",
      "http://127.0.0.1:01024/callback",
      "http://127.0.0.1:65536/callback",
      "http://127.0.0.1:99999/callback",
      "https://127.0.0.1:8080/callback",
      "http://localhost:8080/callback",
      "http://127.0.0.1:8080/callback?x=1",
    ]) {
      expect(isValidCallback(bad)).toBe(false);
    }
  });
});

describe("WEB-10: createCachedResource refresh coalescing and edge cache body cancellation", () => {
  test("coalesces concurrent cold-start and stale-TTL refreshes into a single upstream fetch", async () => {
    const origFetch = globalThis.fetch;
    const origNow = Date.now;
    const api = createApiHandler();
    let now = 1_765_000_000_000;
    Date.now = () => now;

    let fetchCount = 0;
    let releaseGate!: () => void;
    let gate = new Promise<void>((r) => {
      releaseGate = r;
    });

    try {
      globalThis.fetch = (async () => {
        fetchCount++;
        const n = fetchCount;
        await gate;
        return new Response(
          JSON.stringify({
            tag_name: `v0.23.${n}`,
            published_at: "2026-05-01T00:00:00Z",
            html_url: `https://github.com/unzoid/polarity/releases/tag/v0.23.${n}`,
            assets: [],
          }),
          { status: 200, headers: { etag: `W/"gh-${n}"` } },
        );
      }) as unknown as typeof fetch;

      // 1. Cold start: 5 concurrent callers share ONE upstream fetch.
      const coldPromises = Array.from({ length: 5 }, () =>
        api(new Request("https://getpolar.app/api/release")),
      );
      releaseGate();
      const coldResponses = await Promise.all(coldPromises);
      expect(fetchCount).toBe(1);
      for (const res of coldResponses) {
        expect(res.status).toBe(200);
        const body = (await res.json()) as { version: string };
        expect(body.version).toBe("0.23.1");
      }

      // 2. Expire TTL (> 10 min): 5 concurrent callers serve stale immediately and trigger ONLY ONE background refresh & waitUntil.
      now += 11 * 60 * 1000;
      gate = new Promise<void>((r) => {
        releaseGate = r;
      });
      const bgTasks: Promise<unknown>[] = [];
      const ctx = {
        waitUntil(p: Promise<unknown>) {
          bgTasks.push(p);
        },
      };

      const staleResponses = await Promise.all(
        Array.from({ length: 5 }, () => api(new Request("https://getpolar.app/api/release"), ctx)),
      );
      expect(fetchCount).toBe(2);
      expect(bgTasks).toHaveLength(1);
      for (const res of staleResponses) {
        expect(res.status).toBe(200);
        const body = (await res.json()) as { version: string };
        expect(body.version).toBe("0.23.1");
      }

      releaseGate();
      await Promise.all(bgTasks);

      // 3. After background refresh completes, subsequent call serves the fresh entry with no extra fetch.
      const freshRes = await api(new Request("https://getpolar.app/api/release"));
      expect(fetchCount).toBe(2);
      expect(((await freshRes.json()) as { version: string }).version).toBe("0.23.2");
    } finally {
      globalThis.fetch = origFetch;
      Date.now = origNow;
    }
  });

  test("cancels edge-cached Response.body on HEAD and 304 responses", async () => {
    const g = globalThis as unknown as { caches?: { default?: Cache } };
    const origCaches = g.caches;
    const api = createApiHandler();
    let cancelCount = 0;

    const makeCachedResponse = () => {
      const stream = new ReadableStream<Uint8Array>({
        start(controller) {
          controller.enqueue(new TextEncoder().encode('{"version":"0.23.0"}'));
        },
        cancel() {
          cancelCount++;
        },
      });
      return new Response(stream, {
        status: 200,
        headers: {
          "content-type": "application/json; charset=utf-8",
          etag: 'W/"abc-123"',
        },
      });
    };

    try {
      g.caches = {
        default: {
          async match() {
            return makeCachedResponse();
          },
          async put() {},
          async delete() {
            return false;
          },
        } as unknown as Cache,
      };

      const notMod = await api(
        new Request("https://getpolar.app/api/release", {
          headers: { "if-none-match": 'W/"abc-123"' },
        }),
      );
      expect(notMod.status).toBe(304);
      expect(cancelCount).toBe(1);

      const head = await api(
        new Request("https://getpolar.app/api/release", { method: "HEAD" }),
      );
      expect(head.status).toBe(200);
      expect(head.body).toBeNull();
      expect(cancelCount).toBe(2);
    } finally {
      g.caches = origCaches;
    }
  });

  test("coalesced stale callers never write stale entry to edgeCache and call waitUntil only once", async () => {
    const g = globalThis as unknown as { caches?: { default?: Cache } };
    const origCaches = g.caches;
    const origFetch = globalThis.fetch;
    const origNow = Date.now;
    const api = createApiHandler();
    let now = 1_765_000_000_000;
    Date.now = () => now;

    const putPayloads: string[] = [];
    let fetchCount = 0;
    let releaseGate!: () => void;
    let gate = new Promise<void>((r) => {
      releaseGate = r;
    });

    try {
      g.caches = {
        default: {
          async match() {
            // Simulate edge cache miss (e.g. cold PoP / expired s-maxage) while isolate memory holds stale entry.
            return undefined;
          },
          async put(_key: RequestInfo | URL, response: Response) {
            putPayloads.push(await response.text());
          },
          async delete() {
            return false;
          },
        } as unknown as Cache,
      };

      globalThis.fetch = (async () => {
        fetchCount++;
        const n = fetchCount;
        await gate;
        return new Response(
          JSON.stringify({
            tag_name: `v0.23.${n}`,
            published_at: "2026-05-01T00:00:00Z",
            html_url: `https://github.com/unzoid/polarity/releases/tag/v0.23.${n}`,
            assets: [],
          }),
          { status: 200, headers: { etag: `W/"gh-${n}"` } },
        );
      }) as unknown as typeof fetch;

      // 1. Prime isolate cache with v0.23.1.
      const primeBg: Promise<unknown>[] = [];
      const primeCtx = { waitUntil: (p: Promise<unknown>) => { primeBg.push(p); } };
      releaseGate();
      const firstRes = await api(new Request("https://getpolar.app/api/release"), primeCtx);
      expect(firstRes.status).toBe(200);
      await Promise.all(primeBg);
      expect(putPayloads).toHaveLength(1);
      expect(JSON.parse(putPayloads[0]).version).toBe("0.23.1");
      putPayloads.length = 0;

      // 2. Expire isolate TTL (> 10 min) and fire 5 concurrent requests while refresh is pending.
      now += 11 * 60 * 1000;
      gate = new Promise<void>((r) => {
        releaseGate = r;
      });
      const staleBg: Promise<unknown>[] = [];
      const staleCtx = { waitUntil: (p: Promise<unknown>) => { staleBg.push(p); } };

      const staleResponses = await Promise.all(
        Array.from({ length: 5 }, () => api(new Request("https://getpolar.app/api/release"), staleCtx)),
      );
      expect(fetchCount).toBe(2);
      // Only caller #1 starts the background refresh and schedules waitUntil; callers #2..#5 must NOT put stale data!
      expect(staleBg).toHaveLength(1);
      expect(putPayloads).toEqual([]);
      for (const res of staleResponses) {
        expect(res.status).toBe(200);
        expect(((await res.json()) as { version: string }).version).toBe("0.23.1");
      }

      // 3. Once the coalesced refresh finishes, edgeCache receives ONLY the fresh v0.23.2 payload once.
      releaseGate();
      await Promise.all(staleBg);
      expect(putPayloads).toHaveLength(1);
      expect(JSON.parse(putPayloads[0]).version).toBe("0.23.2");
    } finally {
      g.caches = origCaches;
      globalThis.fetch = origFetch;
      Date.now = origNow;
    }
  });
});
