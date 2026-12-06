import { expect, test } from "bun:test";
import { handleApi, parseClosedIssues, parseRelease } from "../web/server/app";
import {
  detectPlatform,
  isMobilePlatform,
  PLATFORM_NAMES,
  platformCtaName,
} from "../web/src/lib/platform";

test("detectPlatform identifies mobile and desktop UAs including iPadOS desktop mode", () => {
  const iphoneSafari =
    "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1";
  const ipadClassic =
    "Mozilla/5.0 (iPad; CPU OS 16_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1";
  const ipodSafari =
    "Mozilla/5.0 (iPod touch; CPU iPhone OS 15_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";
  const macSafari =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Safari/605.1.15";
  const androidChrome =
    "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36";
  const windowsEdge =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36 Edg/126.0.0.0";
  const linuxFirefox =
    "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0";
  const chromeOs =
    "Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

  expect(detectPlatform(iphoneSafari, 5)).toBe("ios");
  expect(detectPlatform(ipadClassic, 5)).toBe("ios");
  expect(detectPlatform(ipodSafari, 5)).toBe("ios");
  // iPadOS reports a Macintosh UA with maxTouchPoints > 1.
  expect(detectPlatform(macSafari, 5)).toBe("ios");
  expect(detectPlatform(macSafari, 0)).toBe("macos");
  expect(detectPlatform(androidChrome, 5)).toBe("android");
  expect(detectPlatform(windowsEdge, 0)).toBe("windows");
  expect(detectPlatform(linuxFirefox, 0)).toBe("linux");
  expect(detectPlatform(chromeOs, 0)).toBe("linux");
  expect(detectPlatform("", 0)).toBeNull();
});

test("detectPlatform respects userAgentData.platform hints", () => {
  expect(detectPlatform("", 0, "iOS")).toBe("ios");
  expect(detectPlatform("", 0, "Android")).toBe("android");
  expect(detectPlatform("", 0, "Windows")).toBe("windows");
  expect(detectPlatform("", 0, "macOS")).toBe("macos");
  expect(detectPlatform("", 5, "macOS")).toBe("ios");
  expect(detectPlatform("", 0, "Linux")).toBe("linux");
  expect(detectPlatform("", 0, "Chrome OS")).toBe("linux");
});

test("mobile platform helpers and labels match expected naming", () => {
  expect(isMobilePlatform("ios")).toBe(true);
  expect(isMobilePlatform("android")).toBe(true);
  expect(isMobilePlatform("macos")).toBe(false);
  expect(isMobilePlatform("windows")).toBe(false);
  expect(isMobilePlatform("linux")).toBe(false);
  expect(isMobilePlatform(null)).toBe(false);
  expect(PLATFORM_NAMES.ios).toBe("iPhone & iPad");
  expect(platformCtaName("ios")).toBe("iOS");
  expect(platformCtaName("android")).toBe("Android");
});

test("parseClosedIssues filters PRs and non-completed items, sorts by closed_at, and caps at 6", () => {
  const mk = (
    number: number,
    closed_at: string | null,
    extra: Record<string, unknown> = {},
  ) => ({
    number,
    title: `Issue ${number}`,
    html_url: `https://github.com/unzoid/polarity/issues/${number}`,
    closed_at,
    state_reason: "completed",
    labels: [{ name: "bug" }],
    ...extra,
  });

  const raw = [
    mk(1, "2026-05-01T10:00:00Z"),
    mk(2, "2026-05-07T10:00:00Z", { pull_request: { url: "https://api.github.com/pulls/2" } }),
    mk(3, "2026-05-06T10:00:00Z", { state_reason: "not_planned" }),
    mk(4, "2026-05-06T12:00:00Z", { state_reason: "duplicate" }),
    mk(5, null),
    mk(6, "2026-05-03T10:00:00Z", { state_reason: null, labels: [{ name: "enhancement" }, { name: "ios" }] }),
    mk(7, "2026-05-05T10:00:00Z"),
    mk(8, "2026-05-02T10:00:00Z"),
    mk(9, "2026-05-04T10:00:00Z"),
    mk(10, "2026-05-08T10:00:00Z"),
    mk(11, "2026-05-09T10:00:00Z"),
  ];

  const parsed = parseClosedIssues(raw);
  expect(parsed.map((i) => i.number)).toEqual([11, 10, 7, 9, 6, 8]);
  expect(parsed[4].labels).toEqual(["enhancement", "ios"]);
  expect(parseClosedIssues({ message: "API rate limit exceeded" })).toEqual([]);
});

test("parseRelease maps all platform installers and skips signatures/sources/tools", () => {
  const mkAsset = (name: string, size = 10_000_000) => ({
    name,
    browser_download_url: `https://github.com/unzoid/polarity/releases/download/v0.23.0/${name}`,
    size,
  });

  const rel = parseRelease({
    tag_name: "v0.23.0",
    published_at: "2026-05-01T00:00:00Z",
    html_url: "https://github.com/unzoid/polarity/releases/tag/v0.23.0",
    assets: [
      mkAsset("Polarity-0.23.0-Windows-x64-setup.exe", 42_000_000),
      mkAsset("Polarity-0.23.0-Windows-x64.msi", 44_000_000),
      mkAsset("Polarity-0.23.0-Windows-x64-setup.exe.sig", 256),
      mkAsset("Polarity-0.23.0-macOS-arm64.dmg", 38_000_000),
      mkAsset("Polarity-0.23.0-macOS-arm64.app.tar.gz", 35_000_000),
      mkAsset("Polarity-0.23.0-Linux-x64.AppImage", 50_000_000),
      mkAsset("Polarity-0.23.0-Linux-x64.deb", 30_000_000),
      mkAsset("Polarity-0.23.0-Linux-x64.rpm", 31_000_000),
      mkAsset("Polarity-0.23.0-Android-arm64-debug.apk", 28_000_000),
      mkAsset("Polarity-0.23.0-iOS-arm64-unsigned.ipa", 24_000_000),
      mkAsset("Sources-Polarity-0.23.0-Windows-x64-mpv.tar", 60_000_000),
      mkAsset("Tools-Polarity-0.23.0-Windows-x64-mpv.zip", 15_000_000),
      mkAsset("latest.json", 1200),
    ],
  });

  expect(rel.version).toBe("0.23.0");
  expect(rel.publishedAt).toBe("2026-05-01T00:00:00Z");
  expect(rel.platforms.windows.map((a) => a.label)).toEqual(["Installer (.exe)", "MSI (.msi)"]);
  expect(rel.platforms.macos.map((a) => a.label)).toEqual(["Apple Silicon (.dmg)"]);
  expect(rel.platforms.linux.map((a) => a.label)).toEqual(["AppImage", ".deb", ".rpm"]);
  expect(rel.platforms.android.map((a) => a.label)).toEqual(["APK"]);
  expect(rel.platforms.ios.map((a) => a.label)).toEqual(["Unsigned IPA"]);
});

test("handleApi returns 503 on rate-limited or empty issues and caches valid responses with ETag", async () => {
  const origFetch = globalThis.fetch;
  let calls = 0;
  let lastUrl = "";
  let lastHeaders: HeadersInit | undefined;

  try {
    expect((await handleApi(new Request("https://polarity.test/api/issues", { method: "POST" }))).status).toBe(405);
    expect((await handleApi(new Request("https://polarity.test/api/unknown"))).status).toBe(404);

    // 1. Cold rate limit (403) -> 503 no-store, never cached.
    globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
      calls++;
      lastUrl = String(input);
      lastHeaders = init?.headers;
      return new Response(JSON.stringify({ message: "rate limit" }), { status: 403 });
    }) as typeof fetch;

    const rateLimited = await handleApi(new Request("https://polarity.test/api/issues"));
    expect(rateLimited.status).toBe(503);
    expect(rateLimited.headers.get("cache-control")).toBe("no-store");
    expect(lastUrl).toContain("per_page=60");
    expect((lastHeaders as Record<string, string>)["x-github-api-version"]).toBe("2022-11-28");

    // 2. Empty parsed list (all PRs) -> 503, not cached.
    globalThis.fetch = (async () => {
      calls++;
      return new Response(
        JSON.stringify([
          {
            number: 99,
            title: "PR only",
            html_url: "https://github.com/unzoid/polarity/pull/99",
            closed_at: "2026-05-01T00:00:00Z",
            pull_request: {},
            labels: [],
          },
        ]),
        { status: 200 },
      );
    }) as typeof fetch;

    const emptyRes = await handleApi(new Request("https://polarity.test/api/issues"));
    expect(emptyRes.status).toBe(503);

    // 3. Valid closed issue -> 200 with ETag, and subsequent If-None-Match returns 304 from cache.
    globalThis.fetch = (async () => {
      calls++;
      return new Response(
        JSON.stringify([
          {
            number: 467,
            title: "Player on phones fits cleanly",
            html_url: "https://github.com/unzoid/polarity/issues/467",
            closed_at: "2026-05-02T12:00:00Z",
            state_reason: "completed",
            labels: [{ name: "ios" }],
          },
        ]),
        { status: 200, headers: { etag: 'W/"gh-1"' } },
      );
    }) as typeof fetch;

    const okRes = await handleApi(new Request("https://polarity.test/api/issues"));
    expect(okRes.status).toBe(200);
    const etag = okRes.headers.get("etag");
    expect(etag).toBeTruthy();
    const data = (await okRes.json()) as { number: number }[];
    expect(data).toHaveLength(1);
    expect(data[0].number).toBe(467);

    const callsBefore304 = calls;
    const notMod = await handleApi(
      new Request("https://polarity.test/api/issues", { headers: { "if-none-match": etag! } }),
    );
    expect(notMod.status).toBe(304);
    expect(calls).toBe(callsBefore304);
  } finally {
    globalThis.fetch = origFetch;
  }
});
