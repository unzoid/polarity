import type { CDPSession, Locator, Page } from "@playwright/test";
import { deepLink, expect, openAnime as navAnime, tauriInvoke, test } from "./fixtures";
import { serveAnimeMock } from "./anilistMock";
import { inventedAnime, LONG_ANIME, longAnimeMedia, longAnimeZip, ONE_SEASON, SHORT_ANIME } from "../src/lib/platform/fake/longAnime";

// Scrolling long pages (#134). Chromium only (runs alone in the `timing` project, #481).
test.skip(({ browserName }) => browserName !== "chromium", "reads Chromium's trace and layer tree");

type TraceEvent = { name: string; ph: string; pid: number; tid: number; dur?: number; args?: { name?: string; data?: { url?: string } } };
const RUNS = 3;

async function mainThread(cdp: CDPSession, run: () => Promise<void>) {
  const events: TraceEvent[] = [];
  const collect = (e: { value: unknown[] }) => void events.push(...(e.value as TraceEvent[]));
  cdp.on("Tracing.dataCollected", collect);
  await cdp.send("Tracing.start", { categories: "devtools.timeline,disabled-by-default-devtools.timeline,cc", transferMode: "ReportEvents" });
  const started = Date.now();
  await run();
  const ms = Date.now() - started;
  const done = new Promise((r) => cdp.once("Tracing.tracingComplete", r));
  await cdp.send("Tracing.end");
  await done;
  cdp.off("Tracing.dataCollected", collect);
  const main = events.find((e) => e.name === "thread_name" && e.args?.name === "CrRendererMain");
  const own = events.filter((e) => e.ph === "X" && e.pid === main?.pid && e.tid === main?.tid);
  const harness = own.filter((e) => e.name === "EvaluateScript" && !e.args?.data?.url).reduce((a, e) => a + (e.dur ?? 0), 0);
  const busy = own.filter((e) => e.name === "RunTask").reduce((a, e) => a + (e.dur ?? 0), 0) - harness;
  const frames = own.filter((e) => e.name === "ProxyMain::BeginMainFrame").map((e) => (e.dur ?? 0) / 1000).sort((a, b) => a - b);
  const pct = (p: number) => (frames.length ? frames[Math.min(frames.length - 1, Math.floor(frames.length * p))] : 0);
  return { busy: busy / 1000 / ms, medianFrame: pct(0.5), p75Frame: pct(0.75), p95Frame: pct(0.95) };
}

async function peakMetrics(cdp: CDPSession) {
  await cdp.send("HeapProfiler.collectGarbage").catch(() => {});
  await cdp.send("Performance.enable");
  const { metrics } = (await cdp.send("Performance.getMetrics")) as { metrics: { name: string; value: number }[] };
  await cdp.send("Performance.disable");
  const get = (name: string) => metrics.find((m) => m.name === name)?.value ?? 0;
  return { jsHeapUsedMb: get("JSHeapUsedSize") / (1024 * 1024), nodes: get("Nodes"), layoutObjects: get("LayoutObjects") };
}

async function emptyBoxRate(app: Page) {
  return app.evaluate(() => {
    let visible = 0, empty = 0;
    for (const img of document.querySelectorAll<HTMLImageElement>(".card img, .poster-card img")) {
      const r = img.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0 || r.bottom < 0 || r.top > window.innerHeight || r.right < 0 || r.left > window.innerWidth) continue;
      visible++;
      if (!img.complete || img.naturalWidth === 0) empty++;
    }
    return { visible, empty, rate: visible > 0 ? empty / visible : 0 };
  });
}

async function layoutUnit(app: Page) {
  return app.evaluate(() => {
    const box = document.createElement("div");
    box.style.cssText = "position:fixed;left:0;top:0;width:600px;visibility:hidden;contain:strict;height:400px";
    for (let i = 0; i < 3000; i++) {
      const s = document.createElement("span");
      s.textContent = `Calibration ${i}`;
      s.style.cssText = "display:inline-block;padding:2px 4px;margin:1px";
      box.append(s);
    }
    document.body.append(box);
    const runs: number[] = [];
    for (let r = 0; r < 9; r++) {
      const t = performance.now();
      box.style.width = `${600 + (r % 2) * 7}px`;
      void box.scrollHeight;
      runs.push(performance.now() - t);
    }
    box.remove();
    runs.sort((a, b) => a - b);
    return runs[Math.floor(runs.length / 2)];
  });
}

const quickest = <T extends Record<string, number>>(runs: T[]): T =>
  Object.fromEntries(Object.keys(runs[0]).map((k) => [k, Math.min(...runs.map((r) => r[k]))])) as T;

async function layerCount(app: Page, cdp: CDPSession) {
  let layers = 0;
  const seen = new Promise<void>((resolve) => cdp.on("LayerTree.layerTreeDidChange", (e: { layers?: unknown[] }) => { if (e.layers) layers = e.layers.length; resolve(); }));
  await cdp.send("LayerTree.enable");
  await app.mouse.move(720, 120);
  await seen;
  await app.waitForTimeout(500);
  await cdp.send("LayerTree.disable");
  return layers;
}

const wheelSteps = async (app: Page, count: number, dy: number, delay: number) => {
  for (let i = 0; i < count; i++) { await app.mouse.wheel(0, dy); await app.waitForTimeout(delay); }
};

const scrollUntilAttached = async (app: Page, scroller: Locator, target: Locator, max: number, delay: number, step: (el: Element) => void) => {
  for (let i = 0; i < max && !(await target.count()); i++) { await scroller.evaluate(step); await app.waitForTimeout(delay); }
};

async function benchShortVsLong<T extends Record<string, number>>(
  app: Page,
  countKey: keyof T,
  runShort: () => Promise<T>,
  runLong: () => Promise<T>,
  beforeNext?: () => Promise<void>,
) {
  const shorts: T[] = [], longs: T[] = [], units: number[] = [];
  for (let run = 0; run < RUNS; run++) {
    if (run && beforeNext) await beforeNext();
    shorts.push(await runShort());
    longs.push(await runLong());
    units.push(await layoutUnit(app));
  }
  const short = quickest(shorts), long = quickest(longs), unit = Math.min(...units), report = JSON.stringify({ shorts, longs, units });
  expect(shorts.every((s) => s[countKey] === SHORT_ANIME.episodes), report).toBe(true);
  expect(Math.min(...longs.map((l) => l[countKey])), report).toBeGreaterThan(0);
  expect(Math.max(...longs.map((l) => l[countKey])), report).toBeLessThanOrEqual(40);
  return { short, long, leeway: Math.max(150, 40 * unit), report };
}

test("Home stays light while it sits still and while it scrolls (#134)", async ({ app }) => {
  test.setTimeout(120_000);
  await app.setViewportSize({ width: 1440, height: 900 });
  const cdp = await app.context().newCDPSession(app);
  await expect(app.locator(".row").first()).toBeVisible();
  await app.waitForTimeout(1500);
  const offscreen = await app.evaluate(() => {
    const skeletons = [...document.querySelectorAll(".row[data-offscreen] .skeleton")];
    return { count: skeletons.length, running: skeletons.flatMap((s) => s.getAnimations()).filter((a) => a.playState === "running").length };
  });
  expect.soft(offscreen.count).toBeGreaterThan(0);
  expect.soft(offscreen.running).toBe(0);
  expect.soft((await mainThread(cdp, () => app.waitForTimeout(2500))).busy).toBeLessThan(0.15);

  await app.mouse.move(720, 500);
  await wheelSteps(app, 40, 400, 40);
  await app.waitForTimeout(1500);
  expect.soft(await layerCount(app, cdp)).toBeLessThan(150);

  const peak = await peakMetrics(cdp);
  expect.soft(peak.jsHeapUsedMb, `peak metrics ${JSON.stringify(peak)}`).toBeLessThan(350);
  expect.soft(peak.nodes, `peak metrics ${JSON.stringify(peak)}`).toBeLessThan(25_000);

  await app.mouse.move(720, 500);
  const runs: { medianFrame: number; p75Frame: number; p95Frame: number; unit: number }[] = [];
  for (let run = 0; run < RUNS; run++) {
    if (run) { await wheelSteps(app, 40, 200, 30); await app.waitForTimeout(500); }
    const { medianFrame, p75Frame, p95Frame } = await mainThread(cdp, () => wheelSteps(app, 40, -200, 30));
    runs.push({ medianFrame, p75Frame, p95Frame, unit: await layoutUnit(app) });
  }
  const { medianFrame, p75Frame, p95Frame, unit } = quickest(runs), budget = Math.max(5 * unit, 15);
  expect.soft(medianFrame, `median ${medianFrame} ms, p75 ${p75Frame} ms, p95 ${p95Frame} ms, layout unit ${unit} ms, budget ${budget} ms, runs ${JSON.stringify(runs)}`).toBeLessThan(budget);
  expect.soft(p75Frame, `p75 frame ${p75Frame} ms`).toBeLessThan(budget * 1.8);
  const boxes = await emptyBoxRate(app);
  expect.soft(boxes.rate, `empty box rate ${JSON.stringify(boxes)}`).toBeLessThanOrEqual(0.2);
});

const answerInventedAnime = (app: Page) =>
  serveAnimeMock(
    app,
    (id) => { const show = inventedAnime(id); return show && longAnimeMedia(show); },
    (id) => { const show = inventedAnime(id); return show && longAnimeZip(show); },
  );

const measureOpenAnime = (app: Page, id: number) =>
  app.evaluate(
    (id) =>
      new Promise<{ top: number; episodes: number; settled: number; longest: number; cards: number }>((resolve) => {
        const tasks: { start: number; end: number }[] = [];
        const watch = new PerformanceObserver((l) => { for (const e of l.getEntries()) tasks.push({ start: e.startTime, end: e.startTime + e.duration }); });
        watch.observe({ type: "longtask" });
        const start = performance.now(), pages = () => document.querySelectorAll(`.anime-detail[data-anime="${id}"]`), before = pages().length;
        const page = () => (pages().length > before ? [...pages()].at(-1) : undefined);
        let top = 0, episodes = 0;
        const look = () => {
          const now = performance.now() - start;
          if (!top && page()?.querySelector(".anime-hero h1")) top = now;
          if (!episodes && page()?.querySelector(".seasons .episode-card")) episodes = now;
          if (!top || !episodes) return void requestAnimationFrame(look);
          setTimeout(() => {
            watch.disconnect();
            const own = tasks.filter((t) => t.end > start).map((t) => ({ start: t.start - start, end: t.end - start }));
            resolve({ top, episodes, settled: Math.max(episodes, ...own.map((t) => t.end)), longest: Math.max(0, ...own.map((t) => t.end - t.start)), cards: page()?.querySelectorAll(".episode-card").length ?? 0 });
          }, 1000);
        };
        requestAnimationFrame(look);
        (window as unknown as { __polarFakeDeepLink: (u: string) => void }).__polarFakeDeepLink(`polarity://anime/anilist/${id}`);
      }),
    id,
  );

test("an anime with 1,200 episodes opens as quickly as a short one (#397)", async ({ app }) => {
  test.setTimeout(120_000);
  await app.setViewportSize({ width: 1440, height: 900 });
  await answerInventedAnime(app);
  await expect(app.locator(".row").first()).toBeVisible();
  await app.waitForTimeout(1000);
  await measureOpenAnime(app, SHORT_ANIME.anilist);
  await measureOpenAnime(app, LONG_ANIME.anilist);
  const { short, long, leeway, report } = await benchShortVsLong(app, "cards", () => measureOpenAnime(app, SHORT_ANIME.anilist), () => measureOpenAnime(app, LONG_ANIME.anilist));
  expect(long.top, report).toBeLessThan(short.top + leeway);
  expect(long.episodes, report).toBeLessThan(short.episodes + leeway);
  expect(long.settled, report).toBeLessThan(short.settled + leeway);
  expect(long.top, report).toBeLessThan(2000);

  const page = app.locator(`.anime-detail[data-anime="${LONG_ANIME.anilist}"]`).last();
  const row = page.locator(".seasons .row-scroller"), last = page.locator(`.episode-card[data-video="${LONG_ANIME.imdb}:2:50"]`);
  await scrollUntilAttached(app, row, last, 40, 50, (el) => el.scrollBy({ left: el.clientWidth, behavior: "instant" }));
  await expect(last).toBeVisible();
  await row.evaluate((el) => el.scrollTo({ left: 0, behavior: "instant" }));
  await page.locator(".episode-card-main").first().focus();
  for (let i = 0; i < 30; i++) await app.keyboard.press("Tab");
  await expect(page.locator(".seasons .row-scroller :focus")).toHaveCount(1);

  await page.getByRole("radio", { name: "List" }).click();
  await page.getByRole("button", { name: "Show all 100 episodes" }).click();
  expect(await page.locator(".episode-list .episode-card").count()).toBeLessThanOrEqual(40);
  await scrollUntilAttached(app, page.locator(".detail-scroll"), last, 60, 50, (el) => el.scrollBy({ top: el.clientHeight, behavior: "instant" }));
  await expect(last).toBeVisible();
  await page.getByRole("radio", { name: "Row" }).click();
});

test("a long show's page opens at the episode you're up to and stays there while its cards come (#397)", async ({ app }) => {
  await answerInventedAnime(app);
  await tauriInvoke(app, "progress_save", { progress: { metaId: LONG_ANIME.imdb, videoId: `${LONG_ANIME.imdb}:4:10`, type: "series", name: "Lanternfield Chronicle", position: 600, duration: 1440, updatedAt: Date.now() } });
  await expect(app.locator(".row").first()).toBeVisible();
  await navAnime(app, LONG_ANIME.anilist);
  const page = app.locator(".anime-detail").last(), upNext = page.locator(`.episode-card[data-video="${LONG_ANIME.imdb}:4:10"]`);
  await expect(upNext).toBeVisible();
  await expect(page.getByRole("radio", { name: "101–200" }).or(page.getByRole("combobox", { name: "Episodes" }))).toBeVisible();
  const inRow = () =>
    upNext.evaluate((card: HTMLElement) => {
      const row = card.closest<HTMLElement>(".row-scroller")!;
      return row.scrollLeft > 0 && card.offsetLeft >= row.scrollLeft && card.offsetLeft + card.offsetWidth <= row.scrollLeft + row.clientWidth + 1;
    });
  expect(await inRow()).toBe(true);
  await app.waitForTimeout(1000);
  expect(await inRow()).toBe(true);
  expect(await page.locator(".seasons .episode-card").count()).toBeLessThanOrEqual(40);
});

test.describe("TV mode", () => {
  test.use({ tv: true, viewport: { width: 1920, height: 1080 } });

  async function openEpisodes(app: Page, imdb: string) {
    await deepLink(app, `polarity://title/series/${imdb}`);
    await app.getByRole("button", { name: "Episodes", exact: true }).focus();
    const opened = await app.evaluate(() => new Promise<number>((resolve) => {
      const start = performance.now();
      const look = () => (document.activeElement?.closest(".tv-episodes-list") ? resolve(performance.now() - start) : requestAnimationFrame(look));
      requestAnimationFrame(look);
      (document.activeElement as HTMLElement | null)?.click();
    }));
    return { opened, rows: await app.locator(".tv-episodes .tv-episode").count() };
  }
  const close = async (app: Page) => { await app.keyboard.press("Backspace"); await expect(app.locator(".tv-episodes")).toHaveCount(0); await app.keyboard.press("Backspace"); };

  test("a season of 1,200 episodes opens its list as quickly as a short one, and the remote reaches its last episode (#436)", async ({ app }) => {
    test.setTimeout(120_000);
    await expect(app.locator(".tv-main")).toBeVisible();
    for (const id of [SHORT_ANIME.imdb, ONE_SEASON.imdb]) { await openEpisodes(app, id); await close(app); }
    const { short, long, leeway, report } = await benchShortVsLong(
      app, "rows",
      async () => { const r = await openEpisodes(app, SHORT_ANIME.imdb); await close(app); return r; },
      () => openEpisodes(app, ONE_SEASON.imdb),
      () => close(app),
    );
    expect(long.opened, report).toBeLessThan(short.opened + leeway);

    const length = await app.locator(".tv-episodes-list").evaluate((el) => ({ all: el.scrollHeight, row: el.querySelector<HTMLElement>(".tv-episode")!.offsetHeight }));
    expect(length.all, JSON.stringify(length)).toBeGreaterThan(length.row * ONE_SEASON.episodes);
    const focusedVideo = () => app.evaluate(() => document.activeElement?.closest<HTMLElement>("[data-video]")?.dataset.video);
    await expect.poll(focusedVideo).toBe(`${ONE_SEASON.imdb}:1:1`);
    for (let i = 0; i < 40; i++) await app.keyboard.press("ArrowDown");
    await expect.poll(focusedVideo).toBe(`${ONE_SEASON.imdb}:1:41`);

    const last = app.locator(`.tv-episode[data-video="${ONE_SEASON.imdb}:1:${ONE_SEASON.episodes}"] .tv-episode-main`);
    await scrollUntilAttached(app, app.locator(".tv-episodes-list"), last, 20, 100, (el) => el.scrollTo({ top: el.scrollHeight, behavior: "instant" }));
    await last.focus();
    await app.keyboard.press("ArrowUp");
    await expect.poll(focusedVideo).toBe(`${ONE_SEASON.imdb}:1:${ONE_SEASON.episodes - 1}`);

    await close(app);
    await tauriInvoke(app, "progress_save", { progress: { metaId: ONE_SEASON.imdb, videoId: `${ONE_SEASON.imdb}:1:700`, type: "series", name: ONE_SEASON.name, season: 1, episode: 700, position: 600, duration: 1440, updatedAt: Date.now() } });
    await openEpisodes(app, ONE_SEASON.imdb);
    await expect.poll(focusedVideo).toBe(`${ONE_SEASON.imdb}:1:700`);
    await expect(app.locator(`.tv-episode[data-video="${ONE_SEASON.imdb}:1:700"]`)).toBeInViewport();
  });
});
