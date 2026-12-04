import type { Page } from "@playwright/test";
import { expect, nav, openAnime, test } from "./fixtures";
import { entryId, LONG, serveAniList } from "./anilistMock";

async function settle(app: Page, count: () => number, quiet = 3000) {
  let last = -1, since = Date.now();
  const end = Date.now() + 40_000;
  while (Date.now() < end) {
    const n = count();
    if (n !== last) [last, since] = [n, Date.now()];
    else if (Date.now() - since >= quiet) break;
    await app.waitForTimeout(250);
  }
  return count();
}

test("the Anime tab and a long franchise's page ask AniList little, and nothing again after a restart (#430)", async ({ app }) => {
  test.setTimeout(240_000);
  const anilist = await serveAniList(app);
  await app.route("https://api.ani.zip/**", (route) => route.fulfill({ status: 404, json: {} }));
  const visit = async (scroll = false) => {
    await nav(app, "Anime");
    if (scroll) {
      await expect(app.locator(".anime-home, .anime-page, main").first()).toBeVisible();
      await settle(app, anilist.count);
      for (let i = 0; i < 12; i++) {
        await app.mouse.wheel(0, 700);
        await app.waitForTimeout(300);
      }
    }
    const tab = await settle(app, anilist.count);
    anilist.reset();
    await openAnime(app, entryId(LONG, 4));
    await expect(app.locator(`.anime-detail[data-anime="${entryId(LONG, 4)}"]`).last()).toBeVisible({ timeout: 20_000 });
    const page = await settle(app, anilist.count);
    return { tab, page };
  };

  const first = await visit(true);
  await expect(app.locator(".seasons-tabs").last()).toBeVisible();
  await expect(app.locator(".seasons-loading")).toHaveCount(0);
  anilist.reset();
  await app.reload();
  const again = await visit(false);
  console.log("ANILIST REQUESTS", JSON.stringify({ tab: first.tab, page: first.page, tabAgain: again.tab, pageAgain: again.page }));
  expect(first.tab).toBeLessThanOrEqual(9);
  expect(first.page).toBeLessThanOrEqual(4);
  expect(again.tab).toBe(0);
  expect(again.page).toBe(0);
});
