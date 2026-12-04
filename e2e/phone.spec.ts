import type { Locator, Page } from "@playwright/test";
import { serveAniList } from "./anilistMock";
import {
  barOverlaps, boxOf, card, expect, expectPlayer, failAnimeHome, initStorage,
  labelShowsWhole, partySurfaces, rectsOf, TALL_LABELS, test, torrentOpens,
} from "./fixtures";

// Phone width (Pixel 7: 412×915, touch): phone shell (src/phone).
const IPHONE_UA = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";
const fitsWidth = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
const bar = (page: Page) => page.getByRole("navigation", { name: "Sections" });
const tapBtn = (scope: Page | Locator, name: string | RegExp, exact = typeof name === "string") => scope.getByRole("button", { name, ...(exact ? { exact: true } : {}) }).tap();
const tapBar = (page: Page, name: string) => tapBtn(bar(page), name);

async function openTitle(page: Page, query: string, name: string): Promise<Locator> {
  await tapBar(page, "Search");
  await page.getByRole("searchbox", { name: "Search" }).fill(query);
  await page.locator(".ph-results").getByRole("button", { name: new RegExp(`^${name}\\b`) }).first().tap();
  const sheet = page.getByRole("dialog", { name });
  await expect(sheet).toBeVisible();
  return sheet;
}
async function playFilm(page: Page) { await tapBtn(await openTitle(page, "glass orchard", "The Glass Orchard"), "Play"); }
async function openPlayer(page: Page) {
  await playFilm(page);
  const player = await expectPlayer(page);
  await expect(player).toHaveAttribute("data-chrome", "false");
  await player.tap({ position: { x: 200, y: 300 } });
  await expect(player).toHaveAttribute("data-chrome", "true");
}
async function openPlayerPanel(page: Page, name: string, pos = { x: 200, y: 300 }) {
  const button = page.locator(".player").getByRole("button", { name, exact: true });
  if (!(await button.isVisible())) await page.locator(".player").tap({ position: pos });
  await button.tap();
}
async function openSettingsList(app: Page) {
  await tapBar(app, "My Polarity");
  await tapBtn(app, "Profiles");
  await tapBtn(app.locator(".sheet"), "App Settings", false);
  await expect(app.locator(".t3s")).toBeVisible();
}
async function openSettingsPage(app: Page, section: string) {
  await openSettingsList(app);
  const settings = app.locator(".t3s");
  await tapBtn(settings, section);
  await expect(settings).toHaveAccessibleName(section);
  return settings;
}
const swipeBack = (app: Page) =>
  app.evaluate(() => {
    const send = (window as unknown as { __polarFakeBackSwipe: (s: object) => void }).__polarFakeBackSwipe, w = window.innerWidth;
    for (const [phase, x] of [["begin", 4], ["move", w * 0.6], ["end", w * 0.6]] as const) send({ phase, x, width: w, velocity: 0 });
  });

type Insets = { top: number; right: number; bottom: number; left: number };
const insets = (page: Page, i: Insets) =>
  page.evaluate((i) => { for (const [side, px] of Object.entries(i)) document.documentElement.style.setProperty(`--safe-${side}`, `${px}px`); }, i);

async function controlsClearOf(page: Page, i: Insets) {
  const { width, height } = page.viewportSize()!;
  const boxes = await page.locator(".player :is(.player-top, .player-bottom) :is(button, input)").evaluateAll((els) =>
    els.filter((e) => (e as HTMLElement).offsetParent).map((e) => ({ name: e.getAttribute("aria-label") ?? e.textContent, ...e.getBoundingClientRect().toJSON() })),
  );
  expect(boxes.length).toBeGreaterThan(3);
  for (const b of boxes) {
    expect.soft(b.top, `${b.name} below the top inset`).toBeGreaterThanOrEqual(i.top);
    expect.soft(b.bottom, `${b.name} above the bottom inset`).toBeLessThanOrEqual(height - i.bottom + (i.bottom ? 12 : 0));
    expect.soft(b.left, `${b.name} right of the left inset`).toBeGreaterThanOrEqual(i.left);
    expect.soft(b.right, `${b.name} left of the right inset`).toBeLessThanOrEqual(width - i.right);
  }
}
async function playTorrentFilm(app: Page) { await initStorage(app, { "polar.fakeTorrents": "1" }); await playFilm(app); }

test("the phone layout: the floating bar at the bottom, no window buttons", async ({ app }) => {
  await expect(app.locator("html")).toHaveAttribute("data-form", "phone");
  await expect(app.locator("html")).toHaveAttribute("data-touch", "true");
  const box = await boxOf(bar(app));
  expect(box.y + box.height).toBeGreaterThan(app.viewportSize()!.height - 120);
  await expect(bar(app).getByRole("button", { name: "Home", exact: true })).toHaveAttribute("aria-current", "page");
  await expect(app.getByRole("button", { name: "Minimize" })).toHaveCount(0);
  await expect(app.locator(".row-paddle").first()).toBeHidden();
  expect(await fitsWidth(app)).toBe(true);
});

test("with the Calendar on, it's in the Profiles sheet, not a place in the bar (#449)", async ({ app }) => {
  await app.goto("/fake.html?showCalendar=true");
  await expect(bar(app).getByRole("button", { name: "Calendar", exact: true })).toHaveCount(0);
  await tapBar(app, "My Polarity");
  await tapBtn(app, "Profiles");
  await tapBtn(app.locator(".sheet"), "Calendar", false);
  await expect(app.getByRole("heading", { level: 1, name: "Calendar" }).first()).toBeVisible();
});

test("search, a title's sheet and the player by touch", async ({ app }) => {
  const sheet = await openTitle(app, "glass orchard", "The Glass Orchard");
  expect(await fitsWidth(app)).toBe(true);
  await tapBtn(sheet, "Play");
  const player = await expectPlayer(app);
  await expect(player).toHaveAttribute("data-chrome", "false");
  for (const state of ["true", "false", "true"]) {
    await player.tap({ position: { x: 200, y: 300 } });
    await expect(player).toHaveAttribute("data-chrome", state);
  }
  await expect(player.getByRole("button", { name: "Back", exact: true })).toBeVisible();
  await expect(player.getByRole("slider", { name: "Volume" })).toHaveCount(0);
  await expect(player.getByRole("button", { name: /^(Mute|Unmute|Volume)$/ })).toHaveCount(0);
  expect(await player.locator("video").evaluate((v: HTMLVideoElement) => [v.volume, v.muted])).toEqual([1, false]);
  await tapBtn(player, "Back");
  await expect(player).toHaveCount(0);
  await expect(sheet).toBeVisible();
  await sheet.getByRole("button", { name: "Close", exact: true }).first().tap();
  await expect(sheet).toHaveCount(0);
});

test("search on a phone is a tab of its own: genres to start from, results as you type, another tab to leave", async ({ app }) => {
  await tapBar(app, "Search");
  await expect(app.getByRole("heading", { level: 1, name: "Search" })).toBeVisible();
  await expect(app.getByRole("button", { name: "Horror", exact: true })).toBeVisible();
  expect(await fitsWidth(app)).toBe(true);
  await app.getByRole("searchbox", { name: "Search" }).fill("orchard");
  await expect(card(app, "Orchard House")).toBeVisible();
  expect(await fitsWidth(app)).toBe(true);
  await tapBar(app, "Home");
  await expect(app.getByRole("heading", { level: 1, name: "Search" })).toHaveCount(0);
});

test("an add-on's catalogs switched on show as Home rows and fit a phone (#206)", async ({ app }) => {
  await initStorage(app, { "polar.prefs": { addonCatalogsHome: '{"on":["example.lists"],"order":[]}' } });
  const picks = app.locator('[data-addon-row="picks"]');
  await expect(picks.getByRole("button", { name: /^Staff Picks · Example Lists/ })).toBeVisible();
  await expect(picks.locator(".ph-poster")).toHaveCount(4);
  await picks.locator(".ph-poster").first().scrollIntoViewIfNeeded();
  await app.waitForTimeout(500);
  await picks.locator(".ph-poster").first().tap();
  await expect(app.getByRole("dialog")).toBeVisible();
  expect(await fitsWidth(app)).toBe(true);
});

test("a sideways swipe on the featured card turns to the next title and back", async ({ app }) => {
  const hero = app.locator(".ph-hero").first();
  await expect(hero).toBeVisible();
  const first = (await hero.getAttribute("aria-label"))!;
  const swipe = (from: number, to: number) =>
    hero.evaluate((el, [f, t]) => {
      const r = el.getBoundingClientRect();
      const touch = (x: number) => [new Touch({ identifier: 7, target: el, clientX: r.left + r.width * x, clientY: r.top + r.height / 2 })];
      el.dispatchEvent(new TouchEvent("touchstart", { touches: touch(f), bubbles: true, cancelable: true }));
      for (let i = 1; i <= 6; i++) el.dispatchEvent(new TouchEvent("touchmove", { touches: touch(f + ((t - f) * i) / 6), bubbles: true, cancelable: true }));
      el.dispatchEvent(new TouchEvent("touchend", { touches: [], bubbles: true, cancelable: true }));
    }, [from, to]);
  await swipe(0.8, 0.2);
  await expect(hero).not.toHaveAttribute("aria-label", first);
  await swipe(0.2, 0.8);
  await expect(hero).toHaveAttribute("aria-label", first);
  await expect(app.getByRole("dialog")).toHaveCount(0);
});

test("a title's action row fits a phone", async ({ app }) => {
  const sheet = await openTitle(app, "kingsbridge", "Kingsbridge");
  const last = sheet.locator(".ps-actions .ps-action").last();
  await expect(last).toBeVisible();
  const box = await boxOf(last);
  expect(box.x + box.width).toBeLessThanOrEqual(app.viewportSize()!.width);
});

test("a title's Add to List saves it to a new playlist from the sheet", async ({ app }) => {
  const sheet = await openTitle(app, "kingsbridge", "Kingsbridge");
  const add = sheet.locator(".ps-actions").getByRole("button", { name: /^(Add to List|Added)$/ });
  await add.tap();
  const list = app.getByRole("dialog", { name: "Add to List" });
  await expect(list.getByRole("checkbox", { name: /My List/ })).toBeVisible();
  await tapBtn(list, "New Playlist", false);
  const naming = app.getByRole("dialog", { name: "New Playlist" });
  await naming.getByLabel("Playlist name").fill("Weekend");
  await tapBtn(naming, "Create Playlist", false);
  await expect(list.getByRole("checkbox", { name: /Weekend/ })).toHaveAttribute("aria-checked", "true");
  await tapBtn(list, "Done", false);
  await expect(add).toHaveAttribute("aria-pressed", "true");
  await expect(add).toHaveText("Added");
});

test("an episode listed for the coming week can be played from the sheet; one further off can't (#143)", async ({ app }) => {
  await app.clock.setFixedTime(new Date("2021-03-09T12:00:00Z"));
  const sheet = await openTitle(app, "kingsbridge", "Kingsbridge");
  await expect(sheet.getByRole("button", { name: "Play episode 2", exact: true })).toBeEnabled();
  await expect(sheet.getByText(/Airs /).first()).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Play episode 3", exact: true })).toBeDisabled();
});

test("on touch, an episode's Download is always there, not waiting for a hover (#79)", async ({ app }) => {
  const sheet = await openTitle(app, "fieldwork", "Fieldwork");
  const download = sheet.locator(".ps-episode-dl").first();
  await expect(download).toBeVisible();
  expect(await download.evaluate((b) => getComputedStyle(b).opacity)).toBe("1");
});

test("a phone has no TV mode (#141)", async ({ app }) => {
  await expect(app.getByRole("button", { name: "TV mode" })).toHaveCount(0);
});

test("the season dropdown is compact, its name shown whole (#151)", async ({ app }) => {
  const sheet = await openTitle(app, "kingsbridge", "Kingsbridge");
  const name = sheet.locator(".ps-season-dropdown .select-value");
  await expect(name).toBeVisible();
  expect(await name.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
  expect(await fitsWidth(app)).toBe(true);
});

test("the season dropdown shows a name's descenders and accents whole (#353)", async ({ app }) => {
  const sheet = await openTitle(app, "kingsbridge", "Kingsbridge");
  const value = sheet.locator(".ps-season-dropdown .select-value");
  await expect(value).toBeVisible();
  for (const name of TALL_LABELS) expect(await labelShowsWhole(value, name), name).toBe(true);
});

test("settings on a phone: the sections, then one section with a way back", async ({ app }) => {
  await openSettingsList(app);
  const profiles = app.locator(".sheet"), settings = app.locator(".t3s");
  await expect(settings).toHaveAccessibleName(/^Settings/);
  const browsing = settings.getByRole("button", { name: "Browsing", exact: true });
  await expect(browsing).toBeVisible();
  await browsing.tap();
  await expect(settings).toHaveAccessibleName("Browsing");
  await expect(browsing).toBeHidden();
  const pages = settings.getByRole("button", { name: /^Home & Title Pages/ });
  await pages.tap();
  await expect(settings.getByRole("switch", { name: /^Show the Calendar/ })).toBeVisible();
  await expect(settings).toHaveAccessibleName("Home & Title Pages");
  const back = profiles.getByRole("button", { name: "Back", exact: true });
  await back.tap(); await expect(pages).toBeVisible();
  await back.tap(); await expect(browsing).toBeVisible();
  await back.tap(); await expect(settings).toHaveCount(0);
  await expect(profiles.getByRole("button", { name: "App Settings" })).toBeVisible();
});

test("the gear in the bar opens Settings straight away", async ({ app }) => {
  await tapBtn(app.locator(".ph-tab[data-active='true'] .ph-head"), "Settings");
  await expect(app.locator(".t3s")).toHaveAccessibleName(/^Settings/);
});

test("a settings page on a phone: no stray arrow in its header, and Back goes to the list, then to the profiles (#455)", async ({ app }) => {
  const settings = await openSettingsPage(app, "Appearance");
  await expect(settings.locator(".t3s-header .t3s-ghost")).toHaveCount(0);
  await app.keyboard.press("Escape");
  await expect(settings.getByRole("button", { name: "Appearance", exact: true })).toBeVisible();
  await expect(settings).toHaveAccessibleName(/^Settings/);
  await app.keyboard.press("Escape");
  await expect(settings).toHaveCount(0);
  await expect(app.locator(".sheet").getByRole("button", { name: "App Settings" })).toBeVisible();
});

test("an add-on's long name and description, unbroken words and a link among them, wrap inside Settings (#456)", async ({ app }) => {
  await app.goto("/fake.html?worst=1");
  const settings = await openSettingsPage(app, "Add-ons");
  await tapBtn(settings, /^Community Archive of Restored Public-Domain Cinema/);
  const description = app.locator(".ft-tray").getByText(/ExampleProvider1\/ExampleProvider2/);
  await expect(description).toBeVisible();
  expect(await fitsWidth(app)).toBe(true);
  const box = await boxOf(description);
  expect(box.x + box.width).toBeLessThanOrEqual(app.viewportSize()!.width);
  expect(await description.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});

test("the player's controls keep clear of the notch and the home indicator, upright and sideways (#172)", async ({ app }) => {
  const upright = { top: 59, right: 0, bottom: 34, left: 0 };
  await insets(app, upright);
  await openPlayer(app);
  await controlsClearOf(app, upright);
  expect(await barOverlaps(app)).toEqual([]);
  await app.setViewportSize({ width: 915, height: 412 });
  const sideways = { top: 0, right: 59, bottom: 21, left: 59 };
  await insets(app, sideways);
  await controlsClearOf(app, sideways);
  expect(await barOverlaps(app)).toEqual([]);
});

test("the trailer fits the screen at every phone width, upright and sideways, its controls inside the insets (#289)", async ({ app }) => {
  const sheet = await openTitle(app, "lanterns", "Paper Lanterns");
  await tapBtn(sheet.locator(".ps-actions"), "Trailer");
  const layer = app.getByRole("dialog", { name: "Paper Lanterns trailer" });
  await expect(layer).toBeVisible();
  const checkBox = (b: { x: number; y: number; width: number; height: number }, w: number, h: number, i: Insets, label: string, checkBottom = true) => {
    expect.soft(b.x, `${label} right of the left inset`).toBeGreaterThanOrEqual(i.left);
    expect.soft(b.x + b.width, `${label} left of the right inset`).toBeLessThanOrEqual(w - i.right + 0.5);
    expect.soft(b.y, `${label} below the top inset`).toBeGreaterThanOrEqual(i.top);
    if (checkBottom) expect.soft(b.y + b.height, `${label} above the bottom inset`).toBeLessThanOrEqual(h - i.bottom + 0.5);
  };
  for (const width of [360, 390, 430]) {
    for (const [w, h, i] of [[width, 800, { top: 59, right: 0, bottom: 34, left: 0 }], [800, width, { top: 0, right: 59, bottom: 21, left: 59 }]] as const) {
      await app.setViewportSize({ width: w, height: h });
      await insets(app, i);
      const at = `${w}×${h}`, video = await boxOf(layer.locator(".trailer-video"));
      checkBox(video, w, h, i, `${at}: the video`, false);
      if (w > h) expect.soft(video.height >= h - i.top - i.bottom - 32 || video.width >= w - i.left - i.right - 96, `${at}: the video fills the height or the width (${video.width}×${video.height})`).toBe(true);
      for (const control of await layer.getByRole("button").all())
        checkBox(await boxOf(control), w, h, i, `${at}: ${(await control.getAttribute("aria-label")) ?? (await control.textContent())}`);
      expect.soft(await fitsWidth(app), `${at}: nothing sticks out sideways`).toBe(true);
    }
  }
  await tapBtn(layer, "Close trailer", false);
  await expect(layer).toHaveCount(0);
});

test.describe("on a tablet", () => {
  test.use({ viewport: { width: 1180, height: 820 } });
  test("the player's controls keep clear of the status bar and the home indicator (#172)", async ({ app }) => {
    await expect(app.locator("html")).toHaveAttribute("data-form", "tablet");
    const tablet = { top: 24, right: 0, bottom: 20, left: 0 };
    await insets(app, tablet);
    await tapBtn(app.locator(".navbar"), "Movies");
    await card(app, "The Glass Orchard").tap();
    await tapBtn(app, "Play");
    const player = await expectPlayer(app);
    await expect(player).toHaveAttribute("data-chrome", "false");
    await player.tap({ position: { x: 200, y: 300 } });
    await expect(player).toHaveAttribute("data-chrome", "true");
    await controlsClearOf(app, tablet);
  });
});

test("on a phone, a long press on a source opens its info; no i button shows (#229)", async ({ app }) => {
  const sheet = await openTitle(app, "glass orchard", "The Glass Orchard");
  await tapBtn(sheet.locator(".ps-actions"), "Sources");
  const overlay = app.locator(".ph-sources-overlay"), row = overlay.locator(".stream-row").last();
  await expect(row).toBeVisible();
  await expect(overlay.locator(".stream-info")).toHaveCount(0);
  await row.dispatchEvent("contextmenu");
  const panel = app.getByRole("dialog", { name: "Source Info" });
  await expect(panel).toContainText("https://media.example/token/•••/4.mp4?apikey=•••");
  expect(await panel.textContent()).not.toContain("TOKEN0000");
  await expect(panel.getByRole("table").getByRole("rowheader", { name: "Total" })).toBeAttached();
  expect(await fitsWidth(app)).toBe(true);
  await tapBtn(panel, "Close", false);
  await expect(panel).toHaveCount(0);
  await expect(overlay).toBeVisible();
});

test("title pages have no colored top gradient and Sources opens as a borderless full-screen overlay", async ({ app }) => {
  const sheet = await openTitle(app, "glass orchard", "The Glass Orchard");
  expect(await sheet.locator(".ps-scroll").evaluate((el) => getComputedStyle(el).backgroundImage)).toBe("none");
  await tapBtn(sheet.locator(".ps-actions"), "Sources");
  const overlay = app.locator(".ph-sources-overlay");
  await expect(overlay).toBeVisible();
  await expect(app.locator(".sheet")).toHaveCount(0);
  const featured = overlay.locator('.stream-row[data-featured="true"]');
  await expect(featured).toBeVisible();
  expect(await featured.evaluate((el) => { const s = getComputedStyle(el); return { bg: s.backgroundColor, shadow: s.boxShadow }; })).toEqual({ bg: "rgba(0, 0, 0, 0)", shadow: "none" });
  await expect(overlay.getByRole("radiogroup", { name: "Picture quality" })).toBeVisible();
  await tapBtn(overlay, "Add-on", false);
  await expect(overlay).toHaveAttribute("data-view", "addon");
  await tapBtn(overlay, /^Open Films/);
  await expect(overlay).toHaveAttribute("data-view", "list");
  await expect(overlay.getByRole("button", { name: "Add-on" })).toContainText("Open Films");
  await tapBtn(overlay, /^Filters/);
  await expect(overlay).toHaveAttribute("data-view", "filters");
  await tapBtn(overlay, "Highest Quality", false);
  await tapBtn(overlay, "Done");
  await expect(overlay).toHaveAttribute("data-view", "list");
  expect(await fitsWidth(app)).toBe(true);
  await tapBtn(overlay, "Close");
  await expect(overlay).toHaveCount(0);
});

test("a phone on its side: each player panel starts under its X, nothing under it (#464)", async ({ app }) => {
  await app.setViewportSize({ width: 915, height: 412 });
  await playFilm(app);
  await expectPlayer(app);
  for (const name of ["Subtitles & Audio", "Sources"]) {
    await openPlayerPanel(app, name, { x: 450, y: 200 });
    const overlay = app.locator('.options-overlay[data-open="true"]'), close = overlay.locator(".options-close");
    await expect(close).toBeVisible();
    const x = await boxOf(close), columns = await rectsOf(overlay.locator(".options-column"));
    expect(columns.length).toBeGreaterThan(0);
    for (const c of columns) {
      expect(c.right <= x.x || c.left >= x.x + x.width || c.bottom <= x.y || c.top >= x.y + x.height, `${name}: a column at ${c.left},${c.top} under the X at ${x.x},${x.y}`).toBe(true);
      expect(c.bottom).toBeLessThanOrEqual(412);
    }
    await close.tap();
    await expect(overlay).toHaveCount(0);
  }
});

test("the player's Sources panel fits a phone upright and sideways, add-on picker and all (#462)", async ({ app }) => {
  await playFilm(app);
  await expectPlayer(app);
  for (const [width, height] of [[412, 915], [915, 412]]) {
    await app.setViewportSize({ width, height });
    await openPlayerPanel(app, "Sources", { x: width / 2, y: height / 2 });
    const column = app.locator('.options-overlay[data-open="true"] .options-column');
    await expect(column.locator(".srcf-addon")).toBeVisible();
    await column.evaluate((el) => Promise.all(el.closest(".options-overlay")!.getAnimations({ subtree: true }).map((a) => a.finished)));
    const box = (sel: string) => boxOf(column.locator(sel).first());
    const [col, title, head, list] = await Promise.all([boxOf(column), box(".options-title"), box(".options-head"), box(".options-list")]);
    const at = `${width}×${height}`;
    expect(col.x, at).toBeGreaterThanOrEqual(0);
    expect(col.x + col.width, at).toBeLessThanOrEqual(width);
    expect(col.y + col.height, at).toBeLessThanOrEqual(height);
    for (const sel of [".srcf-bar > :first-child", ".srcf-addon", ".srcf-filters"]) {
      const b = await box(sel);
      expect(b.y, `${at}: ${sel} under the title`).toBeGreaterThanOrEqual(title.y + title.height);
      expect(b.x + b.width, `${at}: ${sel} inside the panel`).toBeLessThanOrEqual(col.x + col.width + 1);
    }
    const rows = await column.locator(".options-item").evaluateAll((els) => els.map((e) => e.getBoundingClientRect().right));
    expect(rows.length).toBeGreaterThan(0);
    for (const right of rows) expect(right, at).toBeLessThanOrEqual(col.x + col.width + 1);
    expect(list.y + 12, at).toBeGreaterThanOrEqual(head.y + head.height);
    expect(list.height, `${at}: room for the list`).toBeGreaterThan(80);
    expect(await fitsWidth(app)).toBe(true);
    await app.locator('.options-overlay[data-open="true"] .options-close').tap();
    await expect(column).toHaveCount(0);
  }
});

test.describe("signed in, on a fresh profile", () => {
  test.use({ account: true });
  test("starting a watch party in the player leaves one party panel up, with the focus in it (#247)", async ({ app }) => {
    await playFilm(app);
    await expectPlayer(app);
    await expect(app.locator(".player-actions").getByRole("button", { name: "Watch Party" })).toHaveCount(0);
    await expect(app.locator(".player-actions").getByRole("button", { name: "Sleep Timer" })).toHaveCount(0);
    await tapBtn(app.locator(".player-top"), "More");
    await app.getByRole("menuitem", { name: "Watch Party" }).tap();
    await expect(partySurfaces(app)).toHaveCount(1);
    await tapBtn(app, "Start a Watch Party", false);
    await expect(app.getByRole("button", { name: "End Party" })).toBeVisible();
    await expect(partySurfaces(app)).toHaveCount(1);
    await expect(app.getByRole("button", { name: "Copy Invite" })).toBeFocused();
  });
});

test("the torrent notice fits a phone: the upload limit and both buttons inside the screen (#458)", async ({ app }) => {
  await playTorrentFilm(app);
  const notice = app.getByRole("dialog", { name: "Torrent playback" }), width = app.viewportSize()!.width;
  await expect(notice).toBeVisible();
  for (const part of [notice.locator(".torrent-notice-card"), notice.getByRole("textbox", { name: "Upload limit" }), notice.getByRole("button", { name: "Cancel" }), notice.getByRole("button", { name: "Play", exact: true })]) {
    const box = await boxOf(part);
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(width);
  }
  expect(await fitsWidth(app)).toBe(true);
});

test("a section: its list and genre side by side, picked from the chooser (#457)", async ({ app }) => {
  await app.locator(".ph-tab[data-active='true'] .ph-row-more").first().tap();
  const section = app.locator(".ph-pushed .ph-section"), pills = section.locator(".ph-sect-pills .ph-pill");
  await expect(pills).toHaveCount(2);
  await section.evaluate((el) => Promise.all(el.closest(".ph-pushed")!.getAnimations().map((a) => a.finished)));
  const [list, genre] = await Promise.all([boxOf(pills.nth(0)), boxOf(pills.nth(1))]);
  expect(Math.abs(list.y - genre.y)).toBeLessThanOrEqual(1);
  expect(genre.x).toBeGreaterThan(list.x + list.width);
  expect(await fitsWidth(app)).toBe(true);
  await pills.nth(0).tap();
  const chooser = app.getByRole("dialog", { name: "List" });
  await tapBtn(chooser, "Top Rated");
  await expect(chooser).toHaveCount(0);
  await expect(pills.nth(0)).toHaveText(/Top Rated/);
  await expect(section.locator(".ph-sect-grid .ph-poster").first()).toBeVisible();
});

test.describe("on an iPhone", () => {
  test.use({ userAgent: IPHONE_UA });

  test("a torrent source can't play here: no notice, the player says so, nothing is opened (#458)", async ({ app }) => {
    await playTorrentFilm(app);
    await expect(app.getByText("Torrent sources can't play on this device.").first()).toBeVisible({ timeout: 15_000 });
    await expect(app.getByRole("dialog", { name: "Torrent playback" })).toHaveCount(0);
    expect(await torrentOpens(app)).toBe(0);
  });

  test("the back swipe on a settings page goes to the list; on the list it leaves Settings for the profiles (#455)", async ({ app }) => {
    const settings = await openSettingsPage(app, "Add-ons");
    await expect(settings.locator(".t3s-header .t3s-ghost")).toHaveCount(0);
    await swipeBack(app);
    await expect(settings.getByRole("button", { name: "Add-ons", exact: true })).toBeVisible();
    await expect(settings).toHaveAccessibleName(/^Settings/);
    await swipeBack(app);
    await expect(settings).toHaveCount(0);
  });

  test("Subtitles & Audio opens the app's own panel, fitted to the phone, not an iOS menu (#465)", async ({ app }) => {
    await playFilm(app);
    await expectPlayer(app);
    await openPlayerPanel(app, "Subtitles & Audio");
    const overlay = app.locator('.options-overlay[data-open="true"]'), width = app.viewportSize()!.width;
    await expect(overlay).toBeVisible();
    await expect(overlay.locator(".options-column").first()).toBeVisible();
    for (const box of await rectsOf(overlay.locator(".options-column"))) {
      expect(box.left).toBeGreaterThanOrEqual(0);
      expect(box.right).toBeLessThanOrEqual(width);
    }
    expect(await fitsWidth(app)).toBe(true);
  });

  test("the phone shell's places are iOS's own tab bar, and its drawn bar steps aside", async ({ app }) => {
    await expect(app.locator("html")).toHaveAttribute("data-native-tabs", "true");
    await expect(app.locator(".ph-bar")).toBeHidden();
    await expect(bar(app)).toHaveAttribute("data-fake-native", "");
    await expect(bar(app).getByRole("button")).toHaveText(["Home", "Search", "Anime", "My Polarity"]);
    await expect(bar(app).getByRole("button", { name: "Home", exact: true })).toHaveAttribute("aria-current", "page");
    await tapBar(app, "Search");
    await expect(bar(app).getByRole("button", { name: "Search", exact: true })).toHaveAttribute("aria-current", "page");
    await expect(app.getByRole("heading", { level: 1, name: "Search" })).toBeVisible();
  });

  test("a sheet opens at half the screen, expands and closes like iOS's own (#174)", async ({ app }) => {
    await serveAniList(app);
    await tapBar(app, "Anime");
    await tapBtn(app, "Browse All");
    await tapBtn(app, "Filters");
    const sheet = app.locator(".sheet"), height = app.viewportSize()!.height;
    const top = async () => (await boxOf(sheet)).y;
    await expect(sheet).toHaveAttribute("data-detent", "medium");
    await expect.poll(top).toBeGreaterThan(height * 0.45);
    await expect.poll(top).toBeLessThan(height * 0.55);
    await tapBtn(sheet, "Expand", false);
    await expect(sheet).toHaveAttribute("data-detent", "large");
    await expect.poll(top).toBeLessThan(height * 0.05);
    await tapBtn(sheet, "Collapse", false);
    await expect(sheet).toHaveAttribute("data-detent", "medium");
    await sheet.locator(".sheet-body").evaluate((b) => {
      const touch = (y: number) => [new Touch({ identifier: 1, target: b, clientX: 100, clientY: y })];
      b.dispatchEvent(new TouchEvent("touchstart", { touches: touch(700), bubbles: true }));
      b.dispatchEvent(new TouchEvent("touchmove", { touches: touch(660), bubbles: true }));
    });
    await expect(sheet).toHaveAttribute("data-detent", "large");
    await expect.poll(top).toBeLessThan(height * 0.05);
    const header = await boxOf(sheet.locator(".sheet-header"));
    const [x, y] = [header.x + header.width / 2, header.y + header.height / 2];
    await app.mouse.move(x, y);
    await app.mouse.down();
    for (let i = 1; i <= 10; i++) await app.mouse.move(x, y + (height * 0.9 * i) / 10);
    await app.mouse.up();
    await expect(sheet).toHaveCount(0);
  });
});

test.describe("on an iPhone, Back by swiping", () => {
  test.use({ userAgent: IPHONE_UA });

  test("the swipe in from the edge closes a title's sheet (#451)", async ({ app }) => {
    const sheet = await openTitle(app, "glass orchard", "The Glass Orchard");
    await swipeBack(app);
    await expect(sheet).toHaveCount(0);
    await expect(app.getByRole("heading", { level: 1, name: "Search" })).toBeVisible();
  });

  test("over the Sources overlay the swipe closes it and leaves the title where it is (#451)", async ({ app }) => {
    const title = await openTitle(app, "glass orchard", "The Glass Orchard");
    await tapBtn(title.locator(".ps-actions"), "Sources");
    const overlay = app.locator(".ph-sources-overlay");
    await expect(overlay).toBeVisible();
    await swipeBack(app);
    await expect(overlay).toHaveCount(0);
    await expect(title).toBeVisible();
  });
});

test("on mobile data a torrent source doesn't start and says why, until the setting allows it (#207)", async ({ app }) => {
  await app.addInitScript(() => {
    localStorage.setItem("polar.fakeTorrents", "1");
    (window as { polarDevice?: object }).polarDevice = { onMobileData: () => true, batterySaver: () => false };
  });
  await app.reload();
  await playFilm(app);
  const status = app.locator(".player-status");
  await expect(status.getByRole("status")).toHaveText(/^Torrent sources don't play on mobile data\./);
  await expect(app.getByRole("dialog", { name: "Torrent playback" })).toHaveCount(0);
  expect(await torrentOpens(app)).toBe(0);
  await tapBtn(status, "Open Settings", false);
  await expect(app.locator(".player")).toHaveCount(0);
  const settings = app.locator(".t3s.fms-root"), allow = settings.getByRole("switch", { name: /^Play torrent streams on mobile data/ });
  await expect(allow).not.toBeChecked();
  await allow.tap();
  await expect(allow).toBeChecked();
  await tapBtn(settings, "Back");
  await tapBtn(settings, "Close settings");
  await expect(settings).toHaveCount(0);
  await tapBtn(app.getByRole("dialog", { name: "The Glass Orchard" }), "Play");
  await expect(app.getByRole("dialog", { name: "Torrent playback" })).toBeVisible();
});

test("each tab's bar sits right under the status bar, its page right under it, with or without a notch (#450)", async ({ app }) => {
  for (const top of [0, 59]) {
    await insets(app, { top, right: 0, bottom: top ? 34 : 0, left: 0 });
    for (const [tab, first] of [["Home", ".ph-chips"], ["My Polarity", ".ph-scroll > :not(.ph-tint)"]] as const) {
      await tapBar(app, tab);
      const page = app.locator(".ph-tab[data-active='true']"), content = page.locator(first).first();
      await expect(content).toBeVisible();
      const [row, box] = await Promise.all([boxOf(page.locator(".ph-head-row")), boxOf(content)]);
      expect(Math.round(row.y), `${tab}, inset ${top}`).toBe(top);
      const gap = box.y - (row.y + row.height);
      expect(gap, `${tab}, inset ${top}`).toBeGreaterThanOrEqual(-1);
      expect(gap, `${tab}, inset ${top}`).toBeLessThanOrEqual(12);
    }
  }
  await failAnimeHome(app);
  await tapBar(app, "Anime");
  const note = app.locator(".anime-unreachable");
  await expect(note).toBeVisible({ timeout: 15_000 });
  const barBottom = await app.locator(".ph-anime .ph-head").evaluate((e) => e.getBoundingClientRect().bottom);
  await expect.poll(() => note.evaluate((e) => e.getBoundingClientRect().top + parseFloat(getComputedStyle(e).paddingTop))).toBeGreaterThanOrEqual(barBottom);
});

test("the error screen on a phone keeps clear of the controls, and a panel opened over it covers it (#467)", async ({ app }) => {
  await app.goto("/fake.html?sources=filtered");
  await playFilm(app);
  const player = app.locator(".player"), status = player.locator('.player-status[data-failed="true"]');
  await expect(status).toBeVisible();
  await app.setViewportSize({ width: 915, height: 412 });
  await insets(app, { top: 0, right: 59, bottom: 21, left: 59 });
  await expect(player).toHaveAttribute("data-chrome", "true");
  const overlaps = await app.evaluate(() => {
    const boxes = (sel: string) => [...document.querySelectorAll<HTMLElement>(sel)].filter((e) => e.offsetParent).map((e) => ({ name: e.getAttribute("aria-label") ?? e.textContent?.trim(), r: e.getBoundingClientRect() }));
    const controls = boxes(".player :is(.player-top, .player-bottom) :is(button, input)"), mine = boxes(".player-status button");
    const meet = (a: DOMRect, b: DOMRect) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
    return mine.flatMap((m) => controls.filter((c) => meet(m.r, c.r)).map((c) => `${m.name} under ${c.name}`));
  });
  expect(overlaps).toEqual([]);
  await tapBtn(status, "Choose Another Source", false);
  const shade = player.locator('.options-overlay[data-open="true"] .options-shade');
  await expect(shade).toBeVisible();
  expect(await shade.evaluate((e) => getComputedStyle(e).backdropFilter || getComputedStyle(e).getPropertyValue("-webkit-backdrop-filter"))).toContain("blur");
});

test("playing a title hides the phone shell and clears page backgrounds for native mpv playback", async ({ app }) => {
  await openPlayer(app);
  const state = await app.evaluate(() => {
    document.documentElement.dataset.player = "mpv";
    const ph = document.querySelector<HTMLElement>(".ph")!, main = document.querySelector<HTMLElement>(".ph-main")!;
    const sheetClose = document.querySelector<HTMLElement>(".ps-media-buttons .ps-round");
    return {
      playingAttr: ph.hasAttribute("data-playing"),
      mainVisibility: getComputedStyle(main).visibility,
      closeVisibility: sheetClose ? getComputedStyle(sheetClose).visibility : "none",
      bgs: [document.documentElement, document.body, ph].map((el) => getComputedStyle(el).backgroundColor),
    };
  });
  expect([state.playingAttr, state.mainVisibility, state.closeVisibility]).toEqual([true, "hidden", "hidden"]);
  expect(state.bgs).toEqual(["rgba(0, 0, 0, 0)", "rgba(0, 0, 0, 0)", "rgba(0, 0, 0, 0)"]);
});

test("floating settings trays sit near the bottom of the screen even with a home indicator inset", async ({ app }) => {
  await insets(app, { top: 59, right: 0, bottom: 34, left: 0 });
  const settings = await openSettingsPage(app, "Advanced");
  await tapBtn(settings, /^Crop/);
  const tray = app.locator(".ft-tray");
  await expect(tray).toBeVisible();
  await app.waitForTimeout(350);
  const box = await boxOf(tray), gap = app.viewportSize()!.height - (box.y + box.height);
  expect(gap).toBeLessThanOrEqual(28);
  expect(gap).toBeGreaterThanOrEqual(12);
});
