import { test as base, expect, type Locator, type Page } from "@playwright/test";
import { serveMedia } from "./media";

const applyStorage = (entries: Record<string, unknown>) => {
  for (const [k, v] of Object.entries(entries)) {
    if (k === "polar.prefs" && v && typeof v === "object")
      localStorage.setItem(k, JSON.stringify({ ...JSON.parse(localStorage.getItem(k) ?? "{}"), ...(v as Record<string, unknown>) }));
    else localStorage.setItem(k, typeof v === "string" ? v : JSON.stringify(v));
  }
};

type AppRouteResponse = { body: string | Buffer; contentType?: string; headers?: Record<string, string>; status?: number };

export const test = base.extend<{
  tv: boolean;
  account: boolean;
  appQuery: string;
  appStorage: Record<string, unknown> | null;
  appInitScript: string | null;
  appRoutes: Record<string, AppRouteResponse> | null;
  app: Page;
}>({
  tv: [false, { option: true }],
  account: [false, { option: true }],
  appQuery: ["", { option: true }],
  appStorage: [null, { option: true }],
  appInitScript: [null, { option: true }],
  appRoutes: [null, { option: true }],
  app: async ({ page, baseURL, tv, account, appQuery, appStorage, appInitScript, appRoutes, browserName }, use) => {
    const errors: string[] = [];
    const refused = new Set<string>();
    const appOrigin = new URL(baseURL!).origin;
    const isBlockedExternal = (url: URL) =>
      url.origin !== appOrigin && url.protocol.startsWith("http") && url.host !== "media.example";
    page.on("pageerror", (e) => {
      if (browserName === "webkit" && refusedLoad(e, refused, isBlockedExternal)) return;
      errors.push(String(e));
    });
    await page.route(isBlockedExternal, (route) => {
      const reqUrl = route.request().url();
      refused.add(reqUrl);
      try { refused.add(new URL(reqUrl).href); } catch {}
      return route.abort("blockedbyclient");
    });
    await serveMedia(page);
    if (browserName === "webkit") {
      await page.addInitScript(() =>
        document.addEventListener("DOMContentLoaded", () => {
          const s = document.createElement("style");
          s.textContent = "*, *::before, *::after { backdrop-filter: none !important; -webkit-backdrop-filter: none !important; }";
          document.head.append(s);
        }),
      );
    }
    if (tv) await page.addInitScript(() => localStorage.setItem("polar.tvMode", "1"));
    if (appStorage) await page.addInitScript(applyStorage, appStorage);
    if (appInitScript) await page.addInitScript(appInitScript);
    if (appRoutes) {
      for (const [pattern, res] of Object.entries(appRoutes)) {
        await page.route(pattern, (route) => route.fulfill(res));
      }
    }
    const params = new URLSearchParams(appQuery);
    if (account && !params.has("account")) params.set("account", "1");
    const qs = params.toString();
    await page.goto(qs ? `/fake.html?${qs}` : "/fake.html");
    await expect(page.locator("#root > *").first()).toBeAttached();
    await use(page);
    expect(errors, "uncaught errors in the page").toEqual([]);
  },
});

export { expect };

function refusedLoad(e: Error, refused: Set<string>, isBlockedExternal: (url: URL) => boolean): boolean {
  for (const c of [e.message, String(e), (e.stack ?? "").split("\n")[0]]) {
    const m = /^Fetch API cannot load (.+?) due to access control checks\.$/.exec((c ?? "").split("\n")[0]);
    if (!m) continue;
    const norm = m[1].replace(/^(https?):\s+\//, "$1://");
    if (refused.has(norm)) return true;
    try { const u = new URL(norm); if (refused.has(u.href) || isBlockedExternal(u)) return true; } catch {}
  }
  return false;
}

export const card = (page: Page, name: string) => page.getByRole("button", { name: new RegExp(`^${name}\\b`) }).first();
export const clock = (page: Page) => page.locator(".player-remaining").textContent();
export const nav = (page: Page, section: string) => page.getByRole("navigation", { name: "Sections" }).getByRole("button", { name: section, exact: true }).click();
export const boxOf = async (locator: Locator) => (await locator.boundingBox())!;
export const rectsOf = (locator: Locator) => locator.evaluateAll((els) => els.map((e) => e.getBoundingClientRect().toJSON() as DOMRect));
export const pressKeys = async (page: Page, ...keys: string[]) => { for (const key of keys) await page.keyboard.press(key); };
export const closeWith = async (page: Page, key: string, target: Locator) => { await page.keyboard.press(key); await expect(target).toHaveCount(0); };
export const deepLink = (page: Page, url: string) =>
  page.evaluate((u) => (window as unknown as { __polarFakeDeepLink: (u: string) => void }).__polarFakeDeepLink(u), url);
export const openAnime = (page: Page, id: number) => deepLink(page, `polarity://anime/anilist/${id}`);
export const tauriInvoke = <T = unknown>(page: Page, cmd: string, args?: unknown) =>
  page.evaluate(([c, a]) => (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a?: unknown) => Promise<T> } }).__TAURI_INTERNALS__.invoke(c, a), [cmd, args] as const);
export const torrentOpens = (page: Page) => page.evaluate(() => (window as { __torrentOpens?: number }).__torrentOpens ?? 0);
export const readPrefs = (page: Page) => page.evaluate(() => JSON.parse(localStorage.getItem("polar.prefs") ?? "{}") as Record<string, unknown>);
export const openTitle = async (page: Page, section: string, name: string) => { await nav(page, section); await card(page, name).click(); };
export const expectPlayer = async (page: Page) => { const p = page.locator(".player"); await expect(p).toHaveAttribute("data-started", "true"); return p; };
export const playTitle = async (page: Page, section: string, name: string) => {
  await openTitle(page, section, name);
  await page.getByRole("button", { name: "Play", exact: true }).click();
  return expectPlayer(page);
};
export const openProfileMenu = async (page: Page, item: string | RegExp) => {
  await page.getByRole("button", { name: /^Profile/ }).click();
  await page.locator(".dk-profiles, .profile-pop").getByRole("button", { name: item, ...(typeof item === "string" ? { exact: true } : {}) }).click();
};
export const openSettings = async (page: Page, ...sections: string[]) => {
  await openProfileMenu(page, "Settings");
  const s = page.getByRole("dialog", { name: /^Settings/ });
  for (const sec of sections) await s.getByRole("button", { name: sec, exact: true }).click();
  return s;
};
export const closeSettings = async (settings: Locator) => {
  await settings.getByRole("button", { name: "Close settings" }).click();
  await expect(settings).toHaveCount(0);
};
export const seedStorage = async (page: Page, entries: Record<string, unknown>, reload = true) => { await page.evaluate(applyStorage, entries); if (reload) await page.reload(); };
export const initStorage = async (page: Page, entries: Record<string, unknown>, reload = true) => { await page.addInitScript(applyStorage, entries); if (reload) await page.reload(); };
export const captureClipboard = async (page: Page) => {
  await page.evaluate(() => {
    const w = window as unknown as { __copied: string };
    w.__copied = "";
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (t: string) => void (w.__copied = t) } });
  });
  return () => page.evaluate(() => (window as unknown as { __copied: string }).__copied);
};
export const failAnimeHome = (page: Page) =>
  page.evaluate(() => { (window as { __polarFakeAnime?: { home?: () => unknown } }).__polarFakeAnime = { home: () => Promise.reject({ code: "upstream", message: "offline" }) }; });
export const mockAnimeGenreBrowse = (page: Page, show: { imdb: string; name: string; anilist: number }) =>
  page.evaluate((s) => {
    (window as { __polarFakeAnime?: { browse?: (q: { genre?: string; tag?: string }) => unknown } }).__polarFakeAnime = {
      browse: (q) => ({ items: q.genre || q.tag ? [{ id: s.imdb, type: "series", name: s.name, titles: { english: s.name }, anilistId: s.anilist, format: "TV" }] : [], hasNextPage: false }),
    };
  }, show);

export async function serveYouTube(page: Page, opts: { duration?: number; speeds?: number[]; bufferThenPause?: boolean } = {}) {
  const { duration = 120, speeds, bufferThenPause = false } = opts;
  const loads: string[] = [], commands: unknown[][] = [];
  await page.exposeFunction("ytCommand", (c: unknown[]) => void commands.push(c));
  await page.route("https://www.youtube-nocookie.com/**", (route) => {
    loads.push(route.request().url());
    return route.fulfill({
      contentType: "text/html",
      body: `<!doctype html><body style="background:#123"><script>
        let host = null; const speeds = ${JSON.stringify(speeds ?? null)};
        const say = (event, info) => host.postMessage(JSON.stringify({ event, info, id: 1 }), "*");
        addEventListener("message", (e) => {
          const m = JSON.parse(e.data);
          if (m.event === "listening" && !host) { host = e.source; say("onReady"); if (speeds) say("infoDelivery", { availablePlaybackRates: speeds, playbackRate: 1 }); }
          if (m.event !== "command") return;
          window.ytCommand?.([m.func, ...(m.args || [])]);
          if (m.func === "playVideo") { say("infoDelivery", { playerState: ${bufferThenPause ? 3 : 1}, currentTime: 0, duration: ${duration}, videoData: { title: "An Open Film" } }); ${bufferThenPause ? 'setTimeout(() => say("onStateChange", 2), 300);' : ""} }
          if (m.func === "pauseVideo") say("onStateChange", 2);
          if (m.func === "setPlaybackRate" && speeds) say("onPlaybackRateChange", speeds.filter((r) => r <= m.args[0]).at(-1));
        });
      </script></body>`,
    });
  });
  return { loads, commands };
}

export const wakeControls = async (page: Page) => {
  const player = page.locator(".player");
  const box = await player.boundingBox();
  if (!box) return;
  let attempt = 0;
  await expect(async () => {
    const nudge = (attempt++ % 4) * 0.04;
    await page.mouse.move(box.x + box.width * (0.35 + nudge), box.y + box.height * 0.4);
    await page.mouse.move(box.x + box.width * (0.4 + nudge), box.y + box.height * 0.45, { steps: 3 });
    await expect(player).not.toHaveAttribute("data-chrome", "false", { timeout: 1500 });
  }).toPass();
};

export const partySurfaces = (page: Page) =>
  page
    .locator(".party-dialog, .party-link-confirm, .party-popover, .dk-profiles:has(.dk-profiles-view:not([data-view=list])), .profile-pop:has(.profile-pop-view:not([data-view=list])), .tv-party, .tv-join, .tv-friends, .options-overlay[data-open=true]:has(.party-pane, .party-column), .dk-pl-sheet-layer[data-kind=party][data-open=true]")
    .filter({ visible: true });

export const TALL_LABELS = ["Gypsy Jig Spring", "Ça Ÿ Été Ñ Å"];

export const labelShowsWhole = (label: Locator, text: string) =>
  label.evaluate((el, text) => {
    el.textContent = text;
    const range = document.createRange();
    range.selectNodeContents(el);
    const glyphs = range.getBoundingClientRect();
    let clip: Element | null = el;
    while (clip && getComputedStyle(clip).overflowY === "visible") clip = clip.parentElement;
    if (!clip) return true;
    const top = clip.getBoundingClientRect().top + clip.clientTop;
    return glyphs.top >= top - 0.5 && glyphs.bottom <= top + clip.clientHeight + 0.5;
  }, text);

export const backPlace = async (page: Page, which: "navbar" | "player") => {
  const back = page.locator(which === "navbar" ? ".navbar-back.back-button" : ".player-top > .player-back.back-button");
  await expect(back).toBeVisible();
  const place = () =>
    back.evaluate(async (el) => {
      await new Promise((f) => requestAnimationFrame(() => requestAnimationFrame(f)));
      for (let at: Element | null = el; at; at = at.parentElement) if (at.getAnimations().some((a) => a.playState === "running")) return "moving";
      const r = el.getBoundingClientRect();
      return [r.x, r.y, r.width, r.height].map(Math.round).join(",");
    });
  let last = "";
  await expect.poll(async () => (last === (last = await place()) ? last : "moving")).not.toBe("moving");
  return last;
};

export const barOverlaps = (page: Page) =>
  page.locator(".player").evaluate((player) => {
    const shown = (el: Element) => {
      const s = getComputedStyle(el), r = el.getBoundingClientRect();
      return s.visibility !== "hidden" && s.opacity !== "0" && r.width > 0 && r.height > 0;
    };
    const problems: string[] = [];
    for (const bar of player.querySelectorAll(".player-top, .player-bottom")) {
      const parts = [...bar.querySelectorAll("button, input, .player-heading > *, .player-title > *")]
        .filter((el) => shown(el) && !el.closest(".player-volume[data-folded] .player-volume-slider"))
        .map((el) => ({ name: el.getAttribute("aria-label") ?? el.textContent?.slice(0, 24) ?? el.tagName, box: el.getBoundingClientRect() }));
      for (const { name, box } of parts) if (box.left < -0.5 || box.right > innerWidth + 0.5) problems.push(`${name} leaves the window`);
      for (let i = 0; i < parts.length; i++)
        for (let j = i + 1; j < parts.length; j++) {
          const [a, b] = [parts[i].box, parts[j].box];
          if (a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5)
            problems.push(`${parts[i].name} overlaps ${parts[j].name}`);
        }
    }
    return problems;
  });
