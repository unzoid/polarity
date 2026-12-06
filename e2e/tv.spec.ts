import type { Locator, Page } from "@playwright/test";
import {
  boxOf, closeWith, deepLink, expect, expectPlayer, labelShowsWhole,
  mockAnimeGenreBrowse, partySurfaces, pressKeys, serveYouTube, TALL_LABELS, test, torrentOpens,
} from "./fixtures";
import { png } from "./media";
import { FRANCHISE, SHORT_ANIME } from "../src/lib/platform/fake/longAnime";

// TV mode at 1920×1080, driven only by arrow keys, Enter and Backspace.
test.use({ tv: true });

const focused = (page: Page) => page.locator(":focus");
const expectFocus = (page: Page, name: string | RegExp) => expect(focused(page)).toHaveAccessibleName(name);
const playerAction = (page: Page, name: string) => page.locator(".dk-pl-actions").getByRole("button", { name, exact: true });
const focusEnter = async (locator: Locator) => { await locator.focus(); await locator.page().keyboard.press("Enter"); };
const holdEnter = async (page: Page) => { await page.keyboard.down("Enter"); await page.waitForTimeout(700); await page.keyboard.up("Enter"); };
async function openQuietMachines(page: Page) {
  await expectFocus(page, "The Understudies");
  await pressKeys(page, "ArrowDown", "ArrowRight", "ArrowRight", "Enter");
  await expectFocus(page, "Play First Episode");
}
async function playQuietMachines(page: Page) { await openQuietMachines(page); await page.keyboard.press("Enter"); return expectPlayer(page); }
async function checkChipRowNav(page: Page, panel: Locator) {
  await panel.getByRole("group", { name: "Quality" }).getByRole("button").first().focus();
  const row = () => focused(page).evaluate((el) => el.closest(".srcf-chiprow")?.getAttribute("aria-label") ?? "list");
  await page.keyboard.press("ArrowDown"); expect(await row()).toBe("Add-on");
  await page.keyboard.press("ArrowUp"); expect(await row()).toBe("Quality");
}

test("arrows move between cards and Back returns to the same card", async ({ app }) => {
  await expectFocus(app, "The Understudies");
  await pressKeys(app, "ArrowDown");
  await expectFocus(app, "Tidewater");
  await pressKeys(app, "ArrowRight", "ArrowRight");
  await expectFocus(app, "Quiet Machines");
  await pressKeys(app, "Enter");
  await expect(app.getByRole("heading", { level: 1, name: "Quiet Machines" })).toBeVisible();
  await expectFocus(app, "Play First Episode");
  await pressKeys(app, "Backspace");
  await expectFocus(app, "Quiet Machines");
  await expect(app.getByRole("heading", { level: 2, name: "Trending Now" })).toBeVisible();
});

test.describe(() => {
  test.use({ appStorage: { "polar.prefs": { addonCatalogsHome: '{"on":["example.lists"],"order":[]}' } } });
  test("an add-on's catalogs switched on are rails under Trending Now; one that fails leaves itself out (#206)", async ({ app }) => {
    await expectFocus(app, "The Understudies");
    await pressKeys(app, "ArrowDown", "ArrowDown");
    await expect(app.getByRole("heading", { level: 2, name: "Staff Picks · Example Lists" })).toBeVisible();
    await pressKeys(app, "ArrowDown");
    await expect(app.getByRole("heading", { level: 2, name: "Weekend Series · Example Lists" })).toBeVisible();
    await expect(app.getByRole("heading", { level: 2, name: "Late Night · Example Lists" })).toHaveCount(0);
    await pressKeys(app, "Enter");
    await expect(app.getByRole("heading", { level: 1 })).toBeVisible();
  });
});

test("the section tabs are reached from the top row", async ({ app }) => {
  await expectFocus(app, "The Understudies");
  await pressKeys(app, "ArrowUp");
  await expectFocus(app, "Home");
  await pressKeys(app, "ArrowRight", "ArrowRight", "Enter");
  await expectFocus(app, "Movies");
  await pressKeys(app, "ArrowDown");
  await expect(focused(app)).toHaveClass(/tv-card/);
});

test("a title plays from the remote and Back leaves the player", async ({ app }) => {
  await closeWith(app, "Backspace", await playQuietMachines(app));
  await expect(app.getByRole("heading", { level: 1, name: "Quiet Machines" })).toBeVisible();
});

test("a title's lesser actions wait in More Options; Back closes it onto its button", async ({ app }) => {
  await openQuietMachines(app);
  await expect(app.locator(".tv-actions .tv-pill")).toHaveText(["Play First Episode", "Episodes", "Choose Source", "Add to Library", "Details", "More Options"]);
  await focusEnter(app.getByRole("button", { name: "More Options" }));
  const menu = app.getByRole("menu", { name: "Quiet Machines options" });
  await expect(menu.getByRole("menuitem")).toHaveText(["More Like This", "Episode Ratings", "Add to Playlist", "Hide This Title"]);
  await closeWith(app, "Backspace", menu);
  await expectFocus(app, "More Options");
});

test("a title's Details open on its cast, not on the scores above them", async ({ app }) => {
  await openQuietMachines(app);
  await focusEnter(app.getByRole("button", { name: "Details", exact: true }));
  await expect(app.getByRole("dialog", { name: "Details" })).toBeVisible();
  await expect(focused(app)).toHaveClass(/person-open/);
});

test("a show's episode orders sit behind one button; its menu picks one, and Back closes only the menu", async ({ app }) => {
  await openQuietMachines(app);
  await focusEnter(app.getByRole("button", { name: "Episodes", exact: true }));
  const panel = app.getByRole("dialog", { name: "Episodes" }), order = panel.locator(".tv-order-button");
  await expect(order).toContainText("As Aired");
  await expect(panel.getByRole("menuitemradio")).toHaveCount(0);
  await focusEnter(order);
  const menu = app.getByRole("menu", { name: "Episode order" });
  await expect(menu.getByRole("menuitemradio")).toHaveText([/As Aired/, /DVD Order/]);
  await expect(menu.getByRole("menuitemradio", { name: /As Aired/ })).toBeFocused();
  await closeWith(app, "Backspace", menu);
  await expect(order).toBeFocused();
  await expect(panel).toBeVisible();
  await pressKeys(app, "Enter");
  await expect(menu.getByRole("menuitemradio", { name: /As Aired/ })).toBeFocused();
  await pressKeys(app, "ArrowDown");
  await expect(menu.getByRole("menuitemradio", { name: /DVD Order/ })).toBeFocused();
  await closeWith(app, "Enter", menu);
  await expect(order).toContainText("DVD Order");
  await expect(order).toBeFocused();
});

test("in Search, down from a row of results goes to the row under it, not across to the keyboard", async ({ app }) => {
  await expectFocus(app, "The Understudies");
  await pressKeys(app, "ArrowUp");
  await app.getByRole("button", { name: "Search", exact: true }).click();
  await app.locator(".tv-search-results .tv-genre").first().focus();
  await pressKeys(app, "ArrowDown");
  await expect(focused(app)).toHaveClass(/tv-card/);
  expect(await focused(app).evaluate((el) => !!el.closest(".tv-search-results"))).toBe(true);
});

test("in a title's Sources, up and down move between the rows of filter chips (re-test 7)", async ({ app }) => {
  await openQuietMachines(app);
  await focusEnter(app.getByRole("button", { name: "Choose Source" }));
  const panel = app.getByRole("dialog", { name: "Sources" });
  await expect(panel).toBeVisible();
  await checkChipRowNav(app, panel);
});

test("in the player's Sources, up and down move between the rows of filter chips (re-test 7)", async ({ app }) => {
  await playQuietMachines(app);
  await playerAction(app, "Sources").click();
  await checkChipRowNav(app, app.getByRole("dialog", { name: "Sources" }));
});

test("in TV mode's larger type, the player's season dropdown shows a name's descenders and accents whole (#353)", async ({ app }) => {
  await playQuietMachines(app);
  await playerAction(app, "Episodes").click();
  const value = app.getByRole("dialog", { name: "Episodes" }).locator(".dk-pl-season-pill > span").first();
  await expect(value).toBeVisible();
  for (const name of TALL_LABELS) expect(await labelShowsWhole(value, name), name).toBe(true);
});

test("in the player, the remote walks the Episodes list to the season's last episode, and up to the season (#226)", async ({ app }) => {
  await playQuietMachines(app);
  await playerAction(app, "Episodes").click();
  const sheet = app.getByRole("dialog", { name: "Episodes" }), episodes = sheet.locator(".dk-pl-ep-btn");
  await expect(sheet.locator('[aria-current="true"] .dk-pl-ep-btn')).toBeFocused();
  const count = await episodes.count();
  expect(count).toBeGreaterThan(5);
  for (let i = 1; i < count; i++) await app.keyboard.press("ArrowDown");
  await expect(episodes.last()).toBeFocused();
  const list = sheet.locator(".dk-pl-ep-scroll");
  await expect.poll(() =>
    list.evaluate((el) => { const r = el.getBoundingClientRect(), c = el.querySelector(".dk-pl-ep-item:last-child")!.getBoundingClientRect(); return c.top >= r.top - 1 && c.top < r.bottom; }),
  ).toBe(true);
  for (let i = 1; i < count; i++) await app.keyboard.press("ArrowUp");
  await expect(episodes.first()).toBeFocused();
  await expect.poll(() => list.evaluate((el) => el.scrollTop)).toBe(0);
  await pressKeys(app, "ArrowUp");
  await expect(focused(app)).toHaveClass(/dk-pl-season-pill|dk-pl-head-icon/);
  await closeWith(app, "Backspace", sheet);
  await expectFocus(app, "Episodes");
  await expect(app.locator(".player")).toHaveCount(1);
});

test("in a title's Sources, holding OK on a row opens its menu; Info shows the source, the remote scrolls it, Back returns to the row (#229)", async ({ app }) => {
  await openQuietMachines(app);
  await focusEnter(app.getByRole("button", { name: "Choose Source" }));
  const sources = app.getByRole("dialog", { name: "Sources" });
  await expect(sources).toBeVisible();
  const row = sources.locator(".stream-row").last();
  await row.focus();
  await holdEnter(app);
  const menu = app.getByRole("menu", { name: "Source options" });
  await expect(menu).toBeVisible();
  await expectFocus(app, "Info");
  await expect(app.locator(".player")).toHaveCount(0);
  await pressKeys(app, "Enter");

  const info = app.getByRole("dialog", { name: "Source Info" }), body = info.getByTestId("source-info-body");
  await expect(body).toBeFocused();
  await expect(info).toContainText("https://media.example/token/•••/4.mp4?apikey=•••");
  expect(await info.textContent()).not.toContain("TOKEN0000");
  await expect(info.getByRole("table").getByRole("rowheader", { name: "Total" })).toBeAttached();
  expect(await body.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
  await pressKeys(app, "ArrowDown");
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await closeWith(app, "Backspace", info);
  await expect(menu).toHaveCount(0);
  await expect(row).toBeFocused();
  await pressKeys(app, "ContextMenu");
  await expect(menu).toBeVisible();
  await closeWith(app, "Backspace", menu);
  await expect(row).toBeFocused();
});

test("in the player's Sources, holding OK on a row opens its menu, Info opens the panel and Back returns to the row (#229)", async ({ app }) => {
  await playQuietMachines(app);
  await playerAction(app, "Sources").click();
  const row = app.getByRole("radiogroup", { name: "Sources" }).locator(".dk-pl-src-row").last();
  await row.focus();
  await holdEnter(app);
  await expect(app.getByRole("menu", { name: "Source options" })).toBeVisible();
  await expectFocus(app, "Info");
  await pressKeys(app, "ArrowDown");
  await expectFocus(app, "Play This Source");
  await pressKeys(app, "ArrowUp", "Enter");
  const info = app.getByRole("dialog", { name: "Source Info" });
  await expect(info.getByTestId("source-info-body")).toBeFocused();
  expect(await info.textContent()).not.toContain("TOKEN0000");
  await closeWith(app, "Backspace", info);
  await expect(row).toBeFocused();
  await expect(app.locator(".player")).toHaveCount(1);
});

test.describe(() => {
  test.use({ appStorage: { "polar.fakeTorrents": "1", "polar.prefs": { torrentNotice: false } } });
  test("in the player's Sources, OK on a torrent row tries it, after one failed and for the failed one again (#393)", async ({ app }) => {
    await openQuietMachines(app);
    await pressKeys(app, "Enter");
    const choose = app.getByRole("button", { name: "Choose Another Source" });
    await expect(choose).toBeFocused();
    const rows = app.getByRole("radiogroup", { name: "Sources" }).locator(".dk-pl-src-row");
    for (const n of [1, 0]) {
      const before = await torrentOpens(app);
      await pressKeys(app, "Enter");
      await expect(rows.first()).toBeVisible();
      await focusEnter(rows.nth(n));
      await expect.poll(() => torrentOpens(app)).toBe(before + 1);
      await expect(choose).toBeFocused();
    }
  });
});

test.describe("signed in, on a fresh profile", () => {
  test.use({ account: true });

  test("starting a watch party from the remote leaves one party panel up, with the focus in it (#247)", async ({ app }) => {
    await playQuietMachines(app);
    await focusEnter(app.getByRole("button", { name: "Watch Party", exact: true }));
    await expect(partySurfaces(app)).toHaveCount(1);
    await focusEnter(app.getByRole("button", { name: "Start a Watch Party" }));
    await expect(app.getByRole("button", { name: "End Party" })).toBeVisible();
    await expect(partySurfaces(app)).toHaveCount(1);
    await expectFocus(app, /^Copy invite$/i);
  });

  test.describe(() => {
    test.use({ appQuery: "friends=1" });
    test("Friends from the side menu: friends in a party first; OK joins the party (#135)", async ({ app }) => {
      await expect(app.locator(".tv-rail-title", { hasText: "Friends" })).toHaveCount(0);
      await app.getByRole("button", { name: "Menu" }).click();
      await app.getByRole("dialog", { name: "Menu" }).getByRole("button", { name: /^Friends/ }).click();
      const panel = app.getByRole("dialog", { name: "Friends" }), first = panel.locator(".tv-friend").first();
      await expect(first).toContainText("Sam");
      await expect(first).toContainText("In a watch party · Big Buck Bunny");
      await expect(panel).toContainText("1 friend request");
      await focusEnter(first);
      await expect(panel).toContainText("Joining the watch party…");
    });
  });
});

test.describe(() => {
  test.use({ appQuery: "downloads=many" });
  test("Downloads opens from the Library's rail and its shows open and close with the remote (#15)", async ({ app }) => {
    await pressKeys(app, "ArrowUp");
    await app.getByRole("button", { name: "Library", exact: true }).click();
    await app.getByRole("button", { name: "All Downloads" }).click();
    await expect(app.getByRole("heading", { level: 1, name: "Downloads" })).toBeVisible();
    await focusEnter(app.getByRole("button", { name: /^Low Water Station,/ }));
    await expectFocus(app, /^Play S\d+, E\d+/);
    await expect(app.locator(".tv-dl-ep").first()).toBeVisible();
    await pressKeys(app, "Backspace");
    await expectFocus(app, /^Low Water Station,/);
    await pressKeys(app, "ContextMenu");
    const menu = app.getByRole("menu");
    await expect(menu).toBeVisible();
    await focusEnter(menu.getByRole("menuitem", { name: "Delete All" }));
    await expect(menu.getByRole("menuitem", { name: /^Press Again to Delete/ })).toBeVisible();
    await closeWith(app, "Backspace", menu);
    await expectFocus(app, /^Low Water Station,/);
    await pressKeys(app, "Backspace");
    await expectFocus(app, "All Downloads");
  });
});

test.describe(() => {
  test.use({ appQuery: "account=signed-out" });
  test("signed out, the TV offers the phone first; denied, it says so and gets a new code (#133)", async ({ app }) => {
    await expect(app.locator(".si-start-actions button").first()).toHaveAccessibleName("Sign In with Your Phone");
    await focusEnter(app.getByRole("button", { name: "Sign in with your phone" }));
    const code = app.locator(".auth-device-code");
    await expect(code).toHaveText(/^[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}$/);
    const first = await code.textContent();
    await app.evaluate(() => (globalThis as unknown as { __polarFakeTv: { answer(a: boolean): void } }).__polarFakeTv.answer(false));
    await expect(app.getByText("The sign-in was denied on the other device.")).toBeVisible({ timeout: 10_000 });
    await focusEnter(app.getByRole("button", { name: "Get a new code" }));
    await expect(code).toHaveText(/^[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}$/);
    expect(await code.textContent()).not.toBe(first);
  });
});

test.describe(() => {
  test.use({ appQuery: "sources=filtered" });
  test("when Settings' source filters leave out every source, the error screen opens TV's Sources settings (#435)", async ({ app }) => {
    await openQuietMachines(app);
    await pressKeys(app, "Enter");
    const status = app.locator(".player-status");
    await expect(status).toContainText("Your source filters left out every source.");
    await focusEnter(status.getByRole("button", { name: "Open Settings" }));
    await expect(app.locator(".player")).toHaveCount(0);
    await expect(app.locator(".tv-settings")).toContainText("Filters Hide Other Sources");
  });
});

test.describe(() => {
  test.use({ appQuery: "sources=none" });
  test("when no add-on was asked, the error screen opens TV mode's own Add-ons page, staying in TV mode (#435)", async ({ app }) => {
    await openQuietMachines(app);
    await pressKeys(app, "Enter");
    await focusEnter(app.locator(".player-status").getByRole("button", { name: "Open Add-ons" }));
    await expect(app.locator(".tv-main")).toHaveCount(1);
    await expect(app.getByRole("heading", { level: 1, name: "Add-ons" })).toBeVisible();
    await expect(app.getByText("Install Add-on by URL")).toBeVisible();
  });
});

test.describe(() => {
  const letters = `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="100">${Array.from({ length: 10 }, (_, i) => `<rect x="${i * 40}" y="25" width="28" height="50" fill="#fff"/>`).join("")}</svg>`;
  test.use({
    appQuery: "logos=1",
    appRoutes: {
      "https://art.example/logo/**": { body: letters, contentType: "image/svg+xml", headers: { "access-control-allow-origin": "*" } },
    },
  });
  test("Continue Watching cards show the title's logo where it has one, as desktop's do (#437)", async ({ app }) => {
    const first = app.locator(".tv-rail").filter({ has: app.locator(".tv-rail-title", { hasText: "Continue Watching" }) }).locator(".tv-card").first();
    await expect(first.locator("img.tv-card-logo")).toBeVisible();
    await expect(first.locator("img.tv-card-logo")).toHaveAttribute("src", /^https:\/\/art\.example\/logo\/.+\.svg$/);
    await expect(first.locator(".tv-card-name")).toHaveCount(0);
  });
});

test("Continue Watching cards show the name where a title has no logo (#437)", async ({ app }) => {
  const rail = app.locator(".tv-rail").filter({ has: app.locator(".tv-rail-title", { hasText: "Continue Watching" }) });
  await expect(rail.locator(".tv-card").first().locator(".tv-card-name")).toBeVisible();
});

test("the Anime stage shows a later entry's franchise art and logo, as desktop does, never its own banner or name (#431)", async ({ app }) => {
  const [own, fanart, logo] = ["https://art.example/banner/film.png", "https://art.example/fanart/series.png", "https://art.example/clearlogo/series.png"];
  await app.evaluate(
    (item) => { (window as { __polarFakeAnime?: { home?: () => unknown } }).__polarFakeAnime = { home: () => ({ season: [item], trending: [], upcoming: [], top: [], popular: [], movies: [] }) }; },
    { id: FRANCHISE.show.imdb, type: "series", name: FRANCHISE.film.name, titles: { english: FRANCHISE.film.name }, background: fanart, logo, logos: [logo], poster: own, anilistId: FRANCHISE.film.anilist, format: "MOVIE" },
  );
  const dark = png(64, 36, () => [20, 24, 32, 255]), letters = png(400, 100, (x, y) => (y > 25 && y < 75 && x % 40 < 28 ? [255, 255, 255, 255] : [0, 0, 0, 0]));
  await app.route("https://art.example/**", (route) => route.fulfill({ body: route.request().url().includes("clearlogo") ? letters : dark, contentType: "image/png", headers: { "access-control-allow-origin": "*" } }));
  await app.getByRole("button", { name: "Anime", exact: true }).click();
  const stage = app.locator(".tv-stage");
  await expect(stage.locator(".tv-stage-art img").last()).toHaveAttribute("src", fanart);
  await expect(stage.locator(`img[src="${logo}"]`)).toBeVisible();
  await expect(stage.locator(`img[src="${own}"]`)).toHaveCount(0);
  await expect(stage.getByText(FRANCHISE.film.name, { exact: true })).toHaveCount(0);
});

test("a typed genre's rows come in desktop's order: its popular movies and series, its anime, then titles named like it (#338, #431)", async ({ app }) => {
  await mockAnimeGenreBrowse(app, SHORT_ANIME);
  await app.getByRole("button", { name: "Search", exact: true }).click();
  await app.keyboard.type("Action");
  const titles = app.locator(".tv-search-results .tv-rail-title");
  await expect(titles.filter({ hasText: "Popular Action Anime" })).toBeVisible();
  expect((await titles.allTextContents()).map((t) => t.trim()).slice(0, 3)).toEqual(["Popular Action Movies", "Popular Action Series", "Popular Action Anime"]);
});

test.describe("signed in (a YouTube video comes to TV mode in a watch party)", () => {
  test.use({ account: true });

  test("a YouTube video's captions and speed are set from TV's own menus, beside YouTube's player, never over it (#434)", async ({ app }) => {
    const { loads, commands } = await serveYouTube(app, { duration: 600, speeds: [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2] });
    await expectFocus(app, "The Understudies");
    await deepLink(app, "polarity://together?u=https%3A%2F%2Fyoutu.be%2Fabc-DEF_123&n=An%20open%20film");
    await focusEnter(app.getByRole("dialog", { name: "Watch together?" }).getByRole("button", { name: "Watch Together" }));
    const player = await expectPlayer(app), frame = app.locator("iframe.player-youtube"), panel = app.locator('.options-overlay[data-place="beside"]'), bar = app.locator(".player-yt-bar");
    await expect(player).toHaveAttribute("data-engine", "youtube");
    expect(new URL(loads[0]!).searchParams.has("cc_load_policy")).toBe(false);
    const outside = async () => { const [f, p] = await Promise.all([boxOf(frame), boxOf(panel)]); expect(p.x).toBeGreaterThanOrEqual(f.x + f.width - 0.5); };

    await focusEnter(bar.getByRole("button", { name: "Captions" }));
    await expect(panel.getByRole("heading", { name: "Captions" })).toBeVisible();
    await outside();
    await expect(panel).toContainText("a remote can't reach");
    await expectFocus(app, /^Off/);
    await app.waitForTimeout(1500);
    const sent = commands.length;
    await pressKeys(app, "ArrowDown", "Enter");
    await expect.poll(() => loads.length).toBe(2);
    const reloaded = new URL(loads[1]!).searchParams;
    expect([reloaded.get("cc_load_policy"), reloaded.get("cc_lang_pref"), reloaded.get("autoplay")]).toEqual(["1", "en", "1"]);
    await expect.poll(() => commands.slice(sent).find((c) => c[0] === "seekTo")?.[1]).toBeGreaterThan(1);
    await closeWith(app, "Backspace", panel);
    await expect(player).toBeVisible();

    await pressKeys(app, "r");
    await expect(panel.getByRole("heading", { name: "Playback Speed" })).toBeVisible();
    await outside();
    await expect(panel).toContainText("A watch party plays at 1x for everyone.");
    await expect(panel.getByRole("radio")).toHaveCount(0);
    await closeWith(app, "Backspace", panel);

    await focusEnter(bar.locator(".party-badge"));
    await focusEnter(panel.getByRole("button", { name: "End Party" }));
    await expectFocus(app, "End for Everyone?");
    await pressKeys(app, "Enter");
    await expect(bar.locator(".party-badge")).toHaveCount(0);
    await expect(player).toBeVisible();
    await pressKeys(app, "r");
    await expect(panel.getByRole("radio")).toHaveCount(8);
    await focusEnter(panel.getByRole("radio", { name: /^1\.5x/ }));
    await expect.poll(() => commands.findLast((c) => c[0] === "setPlaybackRate")).toEqual(["setPlaybackRate", 1.5]);
    await expect(bar.getByRole("button", { name: "Speed (1.5x)" })).toBeVisible();
    await closeWith(app, "Backspace", panel);
    await closeWith(app, "Backspace", player);
  });
});

test("the Polarity wordmark sits beside the profile and the remote passes it by (#476)", async ({ app }) => {
  await expectFocus(app, "The Understudies");
  const nav = app.locator(".tv-nav");
  const [me, brand, tabs] = await Promise.all([
    boxOf(nav.getByRole("button", { name: "Menu" })), boxOf(nav.getByRole("img", { name: "Polarity" })), boxOf(nav.getByRole("navigation", { name: "Sections" })),
  ]);
  expect(brand.x).toBeGreaterThan(me.x + me.width);
  expect(brand.x + brand.width).toBeLessThan(tabs.x);
  expect(Math.abs(brand.y + brand.height / 2 - (me.y + me.height / 2))).toBeLessThan(3);
});
