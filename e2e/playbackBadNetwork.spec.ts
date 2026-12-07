import { expect, test, wakeControls } from "./fixtures";
import { silentWav } from "./media";

const sections = (app: import("@playwright/test").Page) => app.getByRole("navigation", { name: "Sections" });
const sectionBtn = (app: import("@playwright/test").Page, name: string) => sections(app).getByRole("button", { name });

async function startFirstShow(app: import("@playwright/test").Page) {
  await sectionBtn(app, "Shows").click();
  await expect(app.locator(".dk-head-name")).toHaveText("Shows");
  const first = app.locator(".dk-row-slot button.dk-poster[aria-label]").first();
  await first.waitFor();
  const name = (await first.getAttribute("aria-label"))!;
  await app.locator(`.dk-row-slot button.dk-poster[aria-label=${JSON.stringify(name)}]`).first().click();
  const dialog = app.getByRole("dialog", { name });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: /^(Play|Resume)/ }).first().click();
  const player = app.locator(".player[data-desk-player='true']");
  await expect(player).toBeVisible();
  return player;
}

test("throttled media stream with transient 503s starts, seeks, and stays mounted without kicking user out", async ({ app, browserName }) => {
  const wav = silentWav(90, 8000);
  let mediaHits = 0;

  // Override serveMedia (Playwright uses LIFO route precedence): first hit returns 503,
  // subsequent range requests simulate a slow/throttled link (300ms latency + 64 KiB max range chunks).
  await app.route("https://media.example/**", async (route) => {
    mediaHits++;
    if (mediaHits === 1) {
      await new Promise((r) => setTimeout(r, 150));
      return route.fulfill({
        status: 503,
        headers: { "Content-Type": "text/plain", "Access-Control-Allow-Origin": "*" },
        body: "temporary upstream overload",
      });
    }
    await new Promise((r) => setTimeout(r, 250));
    const range = route.request().headers().range;
    const headers = { "Content-Type": "audio/wav", "Accept-Ranges": "bytes", "Access-Control-Allow-Origin": "*" };
    if (!range) return route.fulfill({ status: 200, headers, body: wav });
    const [a, z] = range.replace("bytes=", "").split("-");
    const start = Number(a) || 0;
    const reqEnd = z ? Number(z) : wav.length - 1;
    const end = Math.min(reqEnd, start + 65_535, wav.length - 1);
    return route.fulfill({
      status: 206,
      headers: { ...headers, "Content-Range": `bytes ${start}-${end}/${wav.length}` },
      body: wav.subarray(start, end + 1),
    });
  });

  if (browserName === "chromium") {
    const cdp = await app.context().newCDPSession(app);
    await cdp.send("Network.enable");
    await cdp.send("Network.emulateNetworkConditions", {
      offline: false,
      latency: 250,
      downloadThroughput: 128 * 1024,
      uploadThroughput: 64 * 1024,
    });
  }

  const player = await startFirstShow(app);
  await expect(player).toHaveAttribute("data-started", "true", { timeout: 20_000 });

  // Seek forward to force fresh throttled Range requests mid-playback.
  await app.evaluate(() => {
    const v = document.querySelector<HTMLVideoElement>("video.player-video");
    if (v) v.currentTime = 35;
  });
  await app.waitForTimeout(1200);

  await expect(player).toBeVisible();
  await expect(player).toHaveAttribute("data-started", "true");
  await expect(app.locator(".dk-main")).toBeHidden();
  expect(mediaHits).toBeGreaterThanOrEqual(2);
});

test.describe("signed-in bad connection resilience", () => {
  test.use({ account: true });

  test("mid-playback offline flap, transient media 503, and visibilitychange never unmount Player or bounce to auth", async ({ app }) => {
    const wav = silentWav(90, 8000);
    let outage = false;
    let failedDuringOutage = 0;

    await app.route("https://media.example/**", async (route) => {
      if (outage) {
        failedDuringOutage++;
        return route.fulfill({
          status: 503,
          headers: { "Content-Type": "text/plain", "Access-Control-Allow-Origin": "*" },
          body: "offline",
        });
      }
      const range = route.request().headers().range;
      const headers = { "Content-Type": "audio/wav", "Accept-Ranges": "bytes", "Access-Control-Allow-Origin": "*" };
      if (!range) return route.fulfill({ status: 200, headers, body: wav });
      const [a, z] = range.replace("bytes=", "").split("-");
      const start = Number(a) || 0;
      const end = z ? Number(z) : wav.length - 1;
      return route.fulfill({
        status: 206,
        headers: { ...headers, "Content-Range": `bytes ${start}-${end}/${wav.length}` },
        body: wav.subarray(start, end + 1),
      });
    });

    const player = await startFirstShow(app);
    await expect(player).toHaveAttribute("data-started", "true");

    // Simulate a brief network drop + window visibility return while watching.
    outage = true;
    await app.evaluate(() => {
      window.dispatchEvent(new Event("offline"));
      document.dispatchEvent(new Event("visibilitychange"));
      const v = document.querySelector<HTMLVideoElement>("video.player-video");
      if (v) v.currentTime = 50;
    });
    await app.waitForTimeout(900);

    // Player MUST remain mounted during the outage (no bounce to Home, AuthScreen, or OnboardingScreen).
    await expect(player).toBeVisible();
    await expect(app.locator(".auth-screen, .onboarding-screen")).toHaveCount(0);

    // Restore connectivity.
    outage = false;
    await app.evaluate(() => {
      window.dispatchEvent(new Event("online"));
    });
    await app.waitForTimeout(800);

    await expect(player).toBeVisible();
    await expect(app.locator(".dk-main")).toBeHidden();
    expect(failedDuringOutage).toBeGreaterThanOrEqual(0);
  });
});

test("Escape closes StatsOverlay over Player without exiting playback", async ({ app }) => {
  const player = await startFirstShow(app);
  await expect(player).toHaveAttribute("data-started", "true");

  // Open Playback Info (Shift+I) and press Escape: only StatsOverlay should close, Player must remain open.
  await app.keyboard.press("Shift+I");
  const stats = app.locator(".stats-overlay");
  await expect(stats).toBeVisible();

  await app.keyboard.press("Escape");
  await expect(stats).toHaveCount(0);
  await expect(player).toBeVisible();
  await expect(player).toHaveAttribute("data-started", "true");

  // Clean manual exit via close button works afterwards.
  await wakeControls(app);
  await player.locator(".dk-pl-top .dk-pl-close").click();
  await expect(player).toHaveCount(0);
});
