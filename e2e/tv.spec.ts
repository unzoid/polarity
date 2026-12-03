import type { Page } from "@playwright/test";
import { expect, labelShowsWhole, partySurfaces, TALL_LABELS, test } from "./fixtures";
import { png } from "./media";
import { FRANCHISE, SHORT_ANIME } from "../src/lib/platform/fake/longAnime";

// TV mode at 1920×1080, driven only by the arrow keys, Enter and Backspace (a remote's Back).
test.use({ tv: true });

const focused = (page: Page) => page.locator(":focus");

async function press(page: Page, ...keys: string[]) {
  for (const key of keys) await page.keyboard.press(key);
}

/** A title page's Choose Source. */
async function chooseSource(page: Page) {
  await page.getByRole("button", { name: "Choose Source" }).focus();
  await press(page, "Enter");
}

/** The player's bar along the bottom (desk's player, at TV's size): Speed, Episodes, Audio & Subtitles, Sources… */
const playerAction = (page: Page, name: string) => page.locator(".dk-pl-actions").getByRole("button", { name, exact: true });

/** Home's second row, third card: Quiet Machines' page. Waits for Home's first card to take the focus, or the keys walk the tabs. */
async function openQuietMachines(page: Page) {
  await expect(focused(page)).toHaveAccessibleName("The Understudies");
  await press(page, "ArrowDown", "ArrowRight", "ArrowRight", "Enter");
}

test("arrows move between cards and Back returns to the same card", async ({ app }) => {
  await expect(focused(app)).toHaveAccessibleName("The Understudies");
  await press(app, "ArrowDown");
  await expect(focused(app)).toHaveAccessibleName("Tidewater");
  await press(app, "ArrowRight", "ArrowRight");
  await expect(focused(app)).toHaveAccessibleName("Quiet Machines");

  await press(app, "Enter");
  await expect(app.getByRole("heading", { level: 1, name: "Quiet Machines" })).toBeVisible();
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");

  await press(app, "Backspace");
  await expect(focused(app)).toHaveAccessibleName("Quiet Machines");
  await expect(app.getByRole("heading", { level: 2, name: "Trending Now" })).toBeVisible();
});

test("an add-on's catalogs switched on are rails under Trending Now; one that fails leaves itself out (#206)", async ({ app }) => {
  await app.addInitScript(() =>
    localStorage.setItem("polar.prefs", JSON.stringify({ ...JSON.parse(localStorage.getItem("polar.prefs") ?? "{}"), addonCatalogsHome: '{"on":["example.lists"],"order":[]}' })),
  );
  await app.reload();
  await expect(focused(app)).toHaveAccessibleName("The Understudies");
  await press(app, "ArrowDown", "ArrowDown");
  await expect(app.getByRole("heading", { level: 2, name: "Staff Picks · Example Lists" })).toBeVisible();
  await press(app, "ArrowDown");
  await expect(app.getByRole("heading", { level: 2, name: "Weekend Series · Example Lists" })).toBeVisible();
  await expect(app.getByRole("heading", { level: 2, name: "Late Night · Example Lists" })).toHaveCount(0);
  await press(app, "Enter");
  await expect(app.getByRole("heading", { level: 1 })).toBeVisible();
});

test("the section tabs are reached from the top row", async ({ app }) => {
  await expect(focused(app)).toHaveAccessibleName("The Understudies");
  await press(app, "ArrowUp");
  await expect(focused(app)).toHaveAccessibleName("Home");
  await press(app, "ArrowRight", "ArrowRight", "Enter");
  await expect(focused(app)).toHaveAccessibleName("Movies");
  await press(app, "ArrowDown");
  await expect(focused(app)).toHaveClass(/tv-card/);
});

test("a title plays from the remote and Back leaves the player", async ({ app }) => {
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await press(app, "Enter");
  await expect(app.locator(".player")).toHaveAttribute("data-started", "true");
  await press(app, "Backspace");
  await expect(app.locator(".player")).toHaveCount(0);
  await expect(app.getByRole("heading", { level: 1, name: "Quiet Machines" })).toBeVisible();
});

test("a title's lesser actions wait in More Options; Back closes it onto its button", async ({ app }) => {
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await expect(app.locator(".tv-actions .tv-pill")).toHaveText(["Play First Episode", "Episodes", "Choose Source", "Add to Library", "Details", "More Options"]);
  await app.getByRole("button", { name: "More Options" }).focus();
  await press(app, "Enter");
  const menu = app.getByRole("menu", { name: "Quiet Machines options" });
  await expect(menu.getByRole("menuitem")).toHaveText(["More Like This", "Episode Ratings", "Add to Playlist", "Hide This Title"]);
  await press(app, "Backspace");
  await expect(menu).toHaveCount(0);
  await expect(focused(app)).toHaveAccessibleName("More Options");
});

test("a title's Details open on its cast, not on the scores above them", async ({ app }) => {
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await app.getByRole("button", { name: "Details", exact: true }).focus();
  await press(app, "Enter");
  await expect(app.getByRole("dialog", { name: "Details" })).toBeVisible();
  await expect(focused(app)).toHaveClass(/person-open/);
});

test("a show's episode orders sit behind one button; its menu picks one, and Back closes only the menu", async ({ app }) => {
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await app.getByRole("button", { name: "Episodes", exact: true }).focus();
  await press(app, "Enter");
  const panel = app.getByRole("dialog", { name: "Episodes" });
  const order = panel.locator(".tv-order-button");
  await expect(order).toContainText("As Aired");
  // No list of orders in the panel itself.
  await expect(panel.getByRole("menuitemradio")).toHaveCount(0);
  await order.focus();
  await press(app, "Enter");
  const menu = app.getByRole("menu", { name: "Episode order" });
  await expect(menu.getByRole("menuitemradio")).toHaveText([/As Aired/, /DVD Order/]);
  await expect(menu.getByRole("menuitemradio", { name: /As Aired/ })).toBeFocused();
  await press(app, "Backspace");
  await expect(menu).toHaveCount(0);
  await expect(order).toBeFocused();
  await expect(panel).toBeVisible();
  await press(app, "Enter");
  await expect(menu.getByRole("menuitemradio", { name: /As Aired/ })).toBeFocused();
  await press(app, "ArrowDown");
  await expect(menu.getByRole("menuitemradio", { name: /DVD Order/ })).toBeFocused();
  await press(app, "Enter");
  await expect(menu).toHaveCount(0);
  await expect(order).toContainText("DVD Order");
  await expect(order).toBeFocused();
});

test("in Search, down from a row of results goes to the row under it, not across to the keyboard", async ({ app }) => {
  await expect(focused(app)).toHaveAccessibleName("The Understudies");
  await press(app, "ArrowUp");
  await app.getByRole("button", { name: "Search", exact: true }).click();
  const results = app.locator(".tv-search-results");
  await results.locator(".tv-genre").first().focus();
  await press(app, "ArrowDown");
  await expect(focused(app)).toHaveClass(/tv-card/);
  expect(await focused(app).evaluate((el) => !!el.closest(".tv-search-results"))).toBe(true);
});

test("in a title's Sources, up and down move between the rows of filter chips (re-test 7)", async ({ app }) => {
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await chooseSource(app);
  const panel = app.getByRole("dialog", { name: "Sources" });
  await expect(panel).toBeVisible();
  const row = () => focused(app).evaluate((el) => el.closest(".srcf-chiprow")?.getAttribute("aria-label") ?? "list");
  await panel.getByRole("group", { name: "Quality" }).getByRole("button").first().focus();
  await press(app, "ArrowDown");
  expect(await row()).toBe("Add-on");
  await press(app, "ArrowUp");
  expect(await row()).toBe("Quality");
});

test("in the player's Sources, up and down move between the rows of filter chips (re-test 7)", async ({ app }) => {
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await press(app, "Enter");
  await expect(app.locator(".player")).toHaveAttribute("data-started", "true");
  await playerAction(app, "Sources").click();
  const head = app.getByRole("dialog", { name: "Sources" });
  await head.getByRole("group", { name: "Quality" }).getByRole("button").first().focus();
  const row = () => focused(app).evaluate((el) => el.closest(".srcf-chiprow")?.getAttribute("aria-label") ?? "list");
  await press(app, "ArrowDown");
  expect(await row()).toBe("Add-on");
  await press(app, "ArrowUp");
  expect(await row()).toBe("Quality");
});

test("in TV mode's larger type, the player's season dropdown shows a name's descenders and accents whole (#353)", async ({ app }) => {
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await press(app, "Enter");
  await expect(app.locator(".player")).toHaveAttribute("data-started", "true");
  await playerAction(app, "Episodes").click();
  const value = app.getByRole("dialog", { name: "Episodes" }).locator(".dk-pl-season-pill > span").first();
  await expect(value).toBeVisible();
  for (const name of TALL_LABELS) expect(await labelShowsWhole(value, name), name).toBe(true);
});

test("in the player, the remote walks the Episodes list to the season's last episode, and up to the season (#226)", async ({ app }) => {
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await press(app, "Enter");
  await expect(app.locator(".player")).toHaveAttribute("data-started", "true");
  await playerAction(app, "Episodes").click();
  const sheet = app.getByRole("dialog", { name: "Episodes" });
  const episodes = sheet.locator(".dk-pl-ep-btn");
  // It opens on the episode playing.
  await expect(sheet.locator('[aria-current="true"] .dk-pl-ep-btn')).toBeFocused();
  const count = await episodes.count();
  expect(count).toBeGreaterThan(5);
  for (let i = 1; i < count; i++) await press(app, "ArrowDown");
  await expect(episodes.last()).toBeFocused();
  const list = sheet.locator(".dk-pl-ep-scroll");
  await expect
    .poll(() =>
      list.evaluate((el) => {
        const r = el.getBoundingClientRect();
        const c = el.querySelector(".dk-pl-ep-item:last-child")!.getBoundingClientRect();
        return c.top >= r.top - 1 && c.top < r.bottom;
      }),
    )
    .toBe(true);
  // Back up the list to its first episode (up and down stay in the list while it has more), then past it to the
  // season and Shuffle above it once the list has come to rest at its top.
  for (let i = 1; i < count; i++) await press(app, "ArrowUp");
  await expect(episodes.first()).toBeFocused();
  await expect.poll(() => list.evaluate((el) => el.scrollTop)).toBe(0);
  await press(app, "ArrowUp");
  await expect(focused(app)).toHaveClass(/dk-pl-season-pill|dk-pl-head-icon/);
  // Back closes the list, onto Episodes; the player stays.
  await press(app, "Backspace");
  await expect(sheet).toHaveCount(0);
  await expect(focused(app)).toHaveAccessibleName("Episodes");
  await expect(app.locator(".player")).toHaveCount(1);
});

test("in a title's Sources, holding OK on a row opens its menu; Info shows the source, the remote scrolls it, Back returns to the row (#229)", async ({ app }) => {
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await chooseSource(app);
  const sources = app.getByRole("dialog", { name: "Sources" });
  await expect(sources).toBeVisible();
  const row = sources.locator(".stream-row").last();
  await row.focus();
  // A short press would play; held, OK opens the row's menu with Info first.
  await app.keyboard.down("Enter");
  await app.waitForTimeout(700);
  await app.keyboard.up("Enter");
  const menu = app.getByRole("menu", { name: "Source options" });
  await expect(menu).toBeVisible();
  await expect(focused(app)).toHaveAccessibleName("Info");
  await expect(app.locator(".player")).toHaveCount(0);
  await press(app, "Enter");

  const info = app.getByRole("dialog", { name: "Source Info" });
  const body = info.getByTestId("source-info-body");
  await expect(body).toBeFocused();
  await expect(info).toContainText("https://media.example/token/•••/4.mp4?apikey=•••");
  expect(await info.textContent()).not.toContain("TOKEN0000");
  await expect(info.getByRole("table").getByRole("rowheader", { name: "Total" })).toBeAttached();
  // Longer than the screen: down scrolls it.
  expect(await body.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
  await press(app, "ArrowDown");
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);

  await press(app, "Backspace");
  await expect(info).toHaveCount(0);
  await expect(menu).toHaveCount(0);
  await expect(row).toBeFocused();

  // The controller's options button opens the same menu; Back closes it onto the row.
  await press(app, "ContextMenu");
  await expect(menu).toBeVisible();
  await press(app, "Backspace");
  await expect(menu).toHaveCount(0);
  await expect(row).toBeFocused();
});

test("in the player's Sources, holding OK on a row opens its menu, Info opens the panel and Back returns to the row (#229)", async ({ app }) => {
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await press(app, "Enter");
  await expect(app.locator(".player")).toHaveAttribute("data-started", "true");
  await playerAction(app, "Sources").click();
  const row = app.getByRole("radiogroup", { name: "Sources" }).locator(".dk-pl-src-row").last();
  await row.focus();
  await app.keyboard.down("Enter");
  await app.waitForTimeout(700);
  await app.keyboard.up("Enter");
  const menu = app.getByRole("menu", { name: "Source options" });
  await expect(menu).toBeVisible();
  await expect(focused(app)).toHaveAccessibleName("Info");
  await press(app, "ArrowDown");
  await expect(focused(app)).toHaveAccessibleName("Play This Source");
  await press(app, "ArrowUp", "Enter");
  const info = app.getByRole("dialog", { name: "Source Info" });
  await expect(info.getByTestId("source-info-body")).toBeFocused();
  expect(await info.textContent()).not.toContain("TOKEN0000");
  await press(app, "Backspace");
  await expect(info).toHaveCount(0);
  await expect(row).toBeFocused();
  // Still in the player, its Sources still open.
  await expect(app.locator(".player")).toHaveCount(1);
});

test("in the player's Sources, OK on a torrent row tries it, after one failed and for the failed one again (#393)", async ({ app }) => {
  await app.addInitScript(() => {
    localStorage.setItem("polar.fakeTorrents", "1");
    localStorage.setItem("polar.prefs", JSON.stringify({ ...JSON.parse(localStorage.getItem("polar.prefs") ?? "{}"), torrentNotice: false }));
  });
  await app.reload();
  const opens = () => app.evaluate(() => (window as { __torrentOpens?: number }).__torrentOpens ?? 0);
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await press(app, "Enter");
  // The fake shell has no engine: each torrent fails.
  const choose = app.getByRole("button", { name: "Choose Another Source" });
  await expect(choose).toBeFocused();
  const rows = app.getByRole("radiogroup", { name: "Sources" }).locator(".dk-pl-src-row");
  for (const n of [1, 0]) {
    const before = await opens();
    await press(app, "Enter");
    await expect(rows.first()).toBeVisible();
    await rows.nth(n).focus();
    await press(app, "Enter");
    await expect.poll(opens).toBe(before + 1);
    await expect(choose).toBeFocused();
  }
});

test.describe("signed in, on a fresh profile", () => {
  test.use({ account: true });

  test("starting a watch party from the remote leaves one party panel up, with the focus in it (#247)", async ({ app }) => {
    await openQuietMachines(app);
    await expect(focused(app)).toHaveAccessibleName("Play First Episode");
    await press(app, "Enter");
    await expect(app.locator(".player")).toHaveAttribute("data-started", "true");
    await app.getByRole("button", { name: "Watch Party", exact: true }).focus();
    await press(app, "Enter");
    await expect(partySurfaces(app)).toHaveCount(1);
    await app.getByRole("button", { name: "Start a Watch Party" }).focus();
    await press(app, "Enter");
    await expect(app.getByRole("button", { name: "End Party" })).toBeVisible();
    await expect(partySurfaces(app)).toHaveCount(1);
    // The remote carries on from inside the panel, not from nowhere.
    await expect(focused(app)).toHaveAccessibleName(/^Copy invite$/i);
  });
  test("Friends from the side menu: friends in a party first; OK joins the party (#135)", async ({ app }) => {
    // Friends turned on (on another device, as far as TV is concerned): the menu's Friends lists them, not Home.
    await app.goto("/fake.html?account=1&friends=1");
    await expect(app.locator(".tv-rail-title", { hasText: "Friends" })).toHaveCount(0);
    await app.getByRole("button", { name: "Menu" }).click();
    await app.getByRole("dialog", { name: "Menu" }).getByRole("button", { name: /^Friends/ }).click();
    const panel = app.getByRole("dialog", { name: "Friends" });
    await expect(panel.locator(".tv-friend").first()).toContainText("Sam");
    await expect(panel.locator(".tv-friend").first()).toContainText("In a watch party · Big Buck Bunny");
    await expect(panel).toContainText("1 friend request");
    await panel.locator(".tv-friend").first().focus();
    await press(app, "Enter");
    await expect(panel).toContainText("Joining the watch party…");
  });
});

test("Downloads opens from the Library's rail and its shows open and close with the remote (#15)", async ({ app }) => {
  await app.goto("/fake.html?downloads=many");
  await press(app, "ArrowUp");
  await app.getByRole("button", { name: "Library", exact: true }).click();
  await app.getByRole("button", { name: "All Downloads" }).click();
  await expect(app.getByRole("heading", { level: 1, name: "Downloads" })).toBeVisible();
  // A show's card opens its episodes, on Play; Back returns to the card.
  const show = app.getByRole("button", { name: /^Low Water Station,/ });
  await show.focus();
  await press(app, "Enter");
  await expect(focused(app)).toHaveAccessibleName(/^Play S\d+, E\d+/);
  await expect(app.locator(".tv-dl-ep").first()).toBeVisible();
  await press(app, "Backspace");
  await expect(focused(app)).toHaveAccessibleName(/^Low Water Station,/);
  // Options on it: its actions beside it, a delete taking a second press; Back closes them onto the card.
  await press(app, "ContextMenu");
  const menu = app.getByRole("menu");
  await expect(menu).toBeVisible();
  const deleteAll = menu.getByRole("menuitem", { name: "Delete All" });
  await deleteAll.focus();
  await press(app, "Enter");
  await expect(menu.getByRole("menuitem", { name: /^Press Again to Delete/ })).toBeVisible();
  await press(app, "Backspace");
  await expect(menu).toHaveCount(0);
  await expect(focused(app)).toHaveAccessibleName(/^Low Water Station,/);
  await press(app, "Backspace");
  await expect(focused(app)).toHaveAccessibleName("All Downloads");
});

test("signed out, the TV offers the phone first; denied, it says so and gets a new code (#133)", async ({ app }) => {
  await app.goto("/fake.html?account=signed-out");
  const phone = app.getByRole("button", { name: "Sign in with your phone" });
  await expect(app.locator(".si-start-actions button").first()).toHaveAccessibleName("Sign In with Your Phone");
  await phone.focus();
  await press(app, "Enter");
  const code = app.locator(".auth-device-code");
  await expect(code).toHaveText(/^[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}$/);
  const first = await code.textContent();
  await app.evaluate(() => (globalThis as unknown as { __polarFakeTv: { answer(a: boolean): void } }).__polarFakeTv.answer(false));
  await expect(app.getByText("The sign-in was denied on the other device.")).toBeVisible({ timeout: 10_000 });
  await app.getByRole("button", { name: "Get a new code" }).focus();
  await press(app, "Enter");
  await expect(code).toHaveText(/^[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}$/);
  expect(await code.textContent()).not.toBe(first);
});

test("when Settings' source filters leave out every source, the error screen opens TV's Sources settings (#435)", async ({ app }) => {
  await app.goto("/fake.html?sources=filtered");
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await press(app, "Enter");
  const status = app.locator(".player-status");
  await expect(status).toContainText("Your source filters left out every source.");
  await status.getByRole("button", { name: "Open Settings" }).focus();
  await press(app, "Enter");
  await expect(app.locator(".player")).toHaveCount(0);
  await expect(app.locator(".tv-settings")).toContainText("Filters Hide Other Sources");
});

test("when no add-on was asked, the error screen opens TV mode's own Add-ons page, staying in TV mode (#435)", async ({ app }) => {
  await app.goto("/fake.html?sources=none");
  await openQuietMachines(app);
  await expect(focused(app)).toHaveAccessibleName("Play First Episode");
  await press(app, "Enter");
  const status = app.locator(".player-status");
  await status.getByRole("button", { name: "Open Add-ons" }).focus();
  await press(app, "Enter");
  // A remote never lands in the pointer-only desktop UI: TV's Settings has an Add-ons page of its own.
  await expect(app.locator(".tv-main")).toHaveCount(1);
  await expect(app.getByRole("heading", { level: 1, name: "Add-ons" })).toBeVisible();
  await expect(app.getByText("Install Add-on by URL")).toBeVisible();
});

test("Continue Watching cards show the title's logo where it has one, as desktop's do (#437)", async ({ app }) => {
  // A wide logo of white letters on clear ground, for every title (fake.html?logos=1).
  const letters = `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="100">${Array.from({ length: 10 }, (_, i) => `<rect x="${i * 40}" y="25" width="28" height="50" fill="#fff"/>`).join("")}</svg>`;
  await app.route("https://art.example/logo/**", (route) => route.fulfill({ body: letters, contentType: "image/svg+xml", headers: { "access-control-allow-origin": "*" } }));
  await app.goto("/fake.html?logos=1");
  const rail = app.locator(".tv-rail").filter({ has: app.locator(".tv-rail-title", { hasText: "Continue Watching" }) });
  const first = rail.locator(".tv-card").first();
  await expect(first.locator("img.tv-card-logo")).toBeVisible();
  await expect(first.locator("img.tv-card-logo")).toHaveAttribute("src", /^https:\/\/art\.example\/logo\/.+\.svg$/);
  await expect(first.locator(".tv-card-name")).toHaveCount(0);
});

test("Continue Watching cards show the name where a title has no logo (#437)", async ({ app }) => {
  const rail = app.locator(".tv-rail").filter({ has: app.locator(".tv-rail-title", { hasText: "Continue Watching" }) });
  await expect(rail.locator(".tv-card").first().locator(".tv-card-name")).toBeVisible();
});

test("the Anime stage shows a later entry's franchise art and logo, as desktop does, never its own banner or name (#431)", async ({ app }) => {
  // The show-first backend hands the stage the franchise's art and logo directly (never the entry's own banner).
  const own = "https://art.example/banner/film.png";
  const fanart = "https://art.example/fanart/series.png";
  const logo = "https://art.example/clearlogo/series.png";
  await app.evaluate(
    ({ item }) => {
      (window as { __polarFakeAnime?: { home?: () => unknown } }).__polarFakeAnime = {
        home: () => ({ season: [item], trending: [], upcoming: [], top: [], popular: [], movies: [] }),
      };
    },
    {
      item: {
        id: FRANCHISE.show.imdb,
        type: "series",
        name: FRANCHISE.film.name,
        titles: { english: FRANCHISE.film.name },
        background: fanart,
        logo,
        logos: [logo],
        poster: own,
        anilistId: FRANCHISE.film.anilist,
        format: "MOVIE",
      },
    },
  );
  // A dark backdrop, and a wide logo of white letters on clear ground.
  const dark = png(64, 36, () => [20, 24, 32, 255]);
  const letters = png(400, 100, (x, y) => (y > 25 && y < 75 && x % 40 < 28 ? [255, 255, 255, 255] : [0, 0, 0, 0]));
  await app.route("https://art.example/**", (route) =>
    route.fulfill({ body: route.request().url().includes("clearlogo") ? letters : dark, contentType: "image/png", headers: { "access-control-allow-origin": "*" } }),
  );
  await app.getByRole("button", { name: "Anime", exact: true }).click();
  const stage = app.locator(".tv-stage");
  await expect(stage.locator(".tv-stage-art img").last()).toHaveAttribute("src", fanart);
  await expect(stage.locator(`img[src="${logo}"]`)).toBeVisible();
  await expect(stage.locator(`img[src="${own}"]`)).toHaveCount(0);
  await expect(stage.getByText(FRANCHISE.film.name, { exact: true })).toHaveCount(0);
});

test("a typed genre's rows come in desktop's order: its popular movies and series, its anime, then titles named like it (#338, #431)", async ({ app }) => {
  // The show-first anime catalog answers a genre or tag query with an invented show, a title search with nothing.
  await app.evaluate((show) => {
    (window as { __polarFakeAnime?: { browse?: (q: { genre?: string; tag?: string }) => unknown } }).__polarFakeAnime = {
      browse: (q) => ({
        items: q.genre || q.tag ? [{ id: show.imdb, type: "series", name: show.name, titles: { english: show.name }, anilistId: show.anilist, format: "TV" }] : [],
        hasNextPage: false,
      }),
    };
  }, SHORT_ANIME);
  await app.getByRole("button", { name: "Search", exact: true }).click();
  await app.keyboard.type("Action");
  const titles = app.locator(".tv-search-results .tv-rail-title");
  await expect(titles.filter({ hasText: "Popular Action Anime" })).toBeVisible();
  const shown = (await titles.allTextContents()).map((t) => t.trim());
  expect(shown.slice(0, 3)).toEqual(["Popular Action Movies", "Popular Action Series", "Popular Action Anime"]);
});

test.describe("signed in (a YouTube video comes to TV mode in a watch party)", () => {
  test.use({ account: true });

  test("a YouTube video's captions and speed are set from TV's own menus, beside YouTube's player, never over it (#434)", async ({ app }) => {
    // A stand-in for YouTube's embed that speaks its IFrame Player API messages: no request leaves the machine.
    // It has the speeds 0.25 to 2, rounds an asked speed toward 1 as YouTube's player does, and notes each load's address.
    const loads: string[] = [];
    const commands: unknown[][] = [];
    await app.exposeFunction("ytCommand", (c: unknown[]) => void commands.push(c));
    await app.route("https://www.youtube-nocookie.com/**", (route) => {
      loads.push(route.request().url());
      return route.fulfill({
        contentType: "text/html",
        body: `<!doctype html><body style="background:#123"><script>
          let host = null;
          const speeds = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2];
          const say = (event, info) => host.postMessage(JSON.stringify({ event, info, id: 1 }), "*");
          addEventListener("message", (e) => {
            const m = JSON.parse(e.data);
            if (m.event === "listening" && !host) {
              host = e.source;
              say("onReady");
              say("infoDelivery", { availablePlaybackRates: speeds, playbackRate: 1 });
            }
            if (m.event !== "command") return;
            window.ytCommand?.([m.func, ...(m.args || [])]);
            if (m.func === "playVideo") say("infoDelivery", { playerState: 1, currentTime: 0, duration: 600, videoData: { title: "An Open Film" } });
            if (m.func === "setPlaybackRate") say("onPlaybackRateChange", speeds.filter((r) => r <= m.args[0]).at(-1));
          });
        </script></body>`,
      });
    });
    await expect(focused(app)).toHaveAccessibleName("The Understudies");
    await app.evaluate(() =>
      (window as unknown as { __polarFakeDeepLink: (u: string) => void }).__polarFakeDeepLink("polarity://together?u=https%3A%2F%2Fyoutu.be%2Fabc-DEF_123&n=An%20open%20film"),
    );
    await app.getByRole("dialog", { name: "Watch together?" }).getByRole("button", { name: "Watch Together" }).focus();
    await press(app, "Enter");
    const player = app.locator(".player");
    const frame = app.locator("iframe.player-youtube");
    await expect(player).toHaveAttribute("data-engine", "youtube");
    await expect(player).toHaveAttribute("data-started", "true");
    expect(new URL(loads[0]!).searchParams.has("cc_load_policy")).toBe(false);
    const panel = app.locator('.options-overlay[data-place="beside"]');
    const outside = async () => {
      const f = (await frame.boundingBox())!;
      const p = (await panel.boundingBox())!;
      expect(p.x).toBeGreaterThanOrEqual(f.x + f.width - 0.5);
    };

    // Captions: the bar's button opens the menu beside the player, which narrows to make room.
    const bar = app.locator(".player-yt-bar");
    await bar.getByRole("button", { name: "Captions" }).focus();
    await press(app, "Enter");
    await expect(panel.getByRole("heading", { name: "Captions" })).toBeVisible();
    await outside();
    await expect(panel).toContainText("a remote can't reach");
    // The focus starts on what's chosen: Off. Down picks the first language, which loads YouTube's player again with it.
    await expect(focused(app)).toHaveAccessibleName(/^Off/);
    // A moment in, so where it goes on from isn't the start.
    await app.waitForTimeout(1500);
    const sent = commands.length;
    await press(app, "ArrowDown", "Enter");
    await expect.poll(() => loads.length).toBe(2);
    const reloaded = new URL(loads[1]!).searchParams;
    expect(reloaded.get("cc_load_policy")).toBe("1");
    expect(reloaded.get("cc_lang_pref")).toBe("en");
    // It was playing, so the new player starts by itself too.
    expect(reloaded.get("autoplay")).toBe("1");
    // The new player goes on where the old one was.
    await expect.poll(() => commands.slice(sent).find((c) => c[0] === "seekTo")?.[1]).toBeGreaterThan(1);
    await press(app, "Backspace");
    await expect(panel).toHaveCount(0);
    await expect(player).toBeVisible();

    // Speed, from the key the remote's speed button sends. In the party everyone plays at 1x, and the menu says so.
    await press(app, "r");
    await expect(panel.getByRole("heading", { name: "Playback Speed" })).toBeVisible();
    await outside();
    await expect(panel).toContainText("A watch party plays at 1x for everyone.");
    await expect(panel.getByRole("radio")).toHaveCount(0);
    await press(app, "Backspace");
    await expect(panel).toHaveCount(0);

    // The party over, the video goes on alone: the menu has the speeds YouTube's player has for it.
    await bar.locator(".party-badge").focus();
    await press(app, "Enter");
    await panel.getByRole("button", { name: "End Party" }).focus();
    await press(app, "Enter");
    await expect(focused(app)).toHaveAccessibleName("End for Everyone?");
    await press(app, "Enter");
    await expect(bar.locator(".party-badge")).toHaveCount(0);
    await expect(player).toBeVisible();
    await press(app, "r");
    await expect(panel.getByRole("radio")).toHaveCount(8);
    await panel.getByRole("radio", { name: /^1\.5x/ }).focus();
    await press(app, "Enter");
    await expect.poll(() => commands.findLast((c) => c[0] === "setPlaybackRate")).toEqual(["setPlaybackRate", 1.5]);
    await expect(bar.getByRole("button", { name: "Speed (1.5x)" })).toBeVisible();
    await press(app, "Backspace");
    await expect(panel).toHaveCount(0);
    // With no panel up, Back leaves the player.
    await press(app, "Backspace");
    await expect(player).toHaveCount(0);
  });
});

test("the Polarity wordmark sits beside the profile and the remote passes it by (#476)", async ({ app }) => {
  await expect(focused(app)).toHaveAccessibleName("The Understudies");
  const nav = app.locator(".tv-nav");
  const [me, brand, tabs] = await Promise.all([
    nav.getByRole("button", { name: "Menu" }).boundingBox(),
    nav.getByRole("img", { name: "Polarity" }).boundingBox(),
    nav.getByRole("navigation", { name: "Sections" }).boundingBox(),
  ]);
  expect(brand!.x).toBeGreaterThan(me!.x + me!.width);
  expect(brand!.x + brand!.width).toBeLessThan(tabs!.x);
  expect(Math.abs(brand!.y + brand!.height / 2 - (me!.y + me!.height / 2))).toBeLessThan(3);
});
