import type { Locator, Page } from "@playwright/test";
import { boxOf, closeWith, expect, test, wakeControls } from "./fixtures";

// Desktop layout (src/desk).

const sections = (app: Page) => app.getByRole("navigation", { name: "Sections" });
const sectionBtn = (app: Page, name: string) => sections(app).getByRole("button", { name });

async function openFirstPoster(app: Page) {
  const first = app.locator(".dk-row-slot button.dk-poster[aria-label]").first();
  await first.waitFor();
  const name = (await first.getAttribute("aria-label"))!;
  await app.locator(`.dk-row-slot button.dk-poster[aria-label=${JSON.stringify(name)}]`).first().click();
  const dialog = app.getByRole("dialog", { name });
  await expect(dialog).toBeVisible();
  return { name, dialog };
}

test("Home has the bar's sections, the featured card and no classic navbar", async ({ app }) => {
  await expect(sections(app).getByRole("button")).toHaveText(["Home", "Shows", "Movies", "Anime", "Library"]);
  await expect(sectionBtn(app, "Home")).toHaveAttribute("aria-current", "page");
  await expect(app.getByRole("button", { name: "Polarity, Home" })).toBeVisible();
  await expect(app.locator(".dk-billboard")).toBeVisible();
  await expect(app.locator(".navbar")).toHaveCount(0);
});

test("a poster opens its title as a dialog over Home, and Escape closes it", async ({ app }) => {
  const { name, dialog } = await openFirstPoster(app);
  await expect(dialog.getByRole("heading", { name, level: 1 })).toBeVisible();
  await expect(dialog.getByRole("tablist", { name: "More about this title" })).toBeVisible();
  await expect(app.locator(".dk-tab-page[data-active='true']")).toHaveCount(0);
  await expect(app.locator(".dk-tab-page[data-shown='true'] .dk-billboard")).toBeVisible();
  await closeWith(app, "Escape", app.locator(".dk-layer"));
  await expect(app.locator(".dk-tab-page[data-active='true']")).toHaveCount(1);
});

test("a title's Add to List tile offers My List and the playlists without closing the title", async ({ app }) => {
  const { dialog } = await openFirstPoster(app);
  await expect(dialog.locator(".dk-t-actions").getByRole("button", { name: "My List", exact: true })).toHaveCount(0);
  const add = dialog.locator(".dk-t-actions").getByRole("button", { name: /^(Add to List|Added)$/ });
  await add.click();
  const menu = app.locator(".playlist-menu"), myList = menu.getByRole("menuitemcheckbox", { name: "My List" });
  const wasSaved = (await myList.getAttribute("aria-checked")) === "true";
  await myList.click();
  await expect(myList).toHaveAttribute("aria-checked", String(!wasSaved));
  await menu.getByRole("button", { name: "New Playlist" }).click();
  await menu.getByPlaceholder("Playlist name").fill("Weekend");
  await menu.getByRole("button", { name: "Create" }).click();
  await expect(menu.getByRole("menuitemcheckbox", { name: /Weekend/ })).toHaveAttribute("aria-checked", "true");
  await expect(add).toHaveAttribute("aria-pressed", "true");
  await expect(add).toHaveText("Added");
  await expect(dialog).toBeVisible();
  if (process.env.PLAYLIST_SHOT) { await app.waitForTimeout(700); await app.screenshot({ path: process.env.PLAYLIST_SHOT }); }
});

test("an episode listed for the coming week plays and says when it airs; one further off waits (#143)", async ({ app }) => {
  await app.clock.setFixedTime(new Date("2021-03-09T12:00:00Z"));
  await app.getByRole("button", { name: "Search", exact: true }).click();
  await app.getByRole("searchbox", { name: "Search" }).fill("kingsbridge");
  await app.locator(".dk-search .dk-poster[aria-label='Kingsbridge']").first().click();
  const dialog = app.getByRole("dialog", { name: "Kingsbridge" });
  const soon = dialog.locator(".dk-ep-card").filter({ hasText: "EPISODE 2" });
  await expect(soon.getByRole("button", { name: "Play episode 2" })).toBeEnabled();
  await expect(soon.locator(".dk-ep-date")).toHaveText(/^Airs /);
  await expect(soon.getByRole("button", { name: "Sources for episode 2" })).toBeVisible();
  const later = dialog.locator(".dk-ep-card").filter({ hasText: "EPISODE 3" });
  await expect(later.getByRole("button", { name: "Play episode 3" })).toBeDisabled();
  await expect(later.locator(".dk-ep-date")).toHaveText(/^Coming /);
});

test("Shows narrows Home, Genres picks a genre, and ✕ goes back to all shows", async ({ app }) => {
  await sectionBtn(app, "Shows").click();
  await expect(sectionBtn(app, "Shows")).toHaveAttribute("aria-current", "page");
  await expect(app.locator(".dk-head-name")).toHaveText("Shows");
  await app.locator(".dk-head-genres").click();
  await app.getByRole("dialog", { name: "Categories" }).getByRole("button", { name: "Drama", exact: true }).click();
  await expect(app.locator(".dk-head-genres")).toHaveText("Drama");
  await app.getByRole("button", { name: "All Shows" }).click();
  await expect(app.locator(".dk-head-genres")).toHaveText("Genres");
});

test("the bar's search opens into a field, shows results as posters, and closing it goes Home", async ({ app }) => {
  await app.getByRole("button", { name: "Search", exact: true }).click();
  const field = app.getByRole("searchbox", { name: "Search" });
  await expect(field).toBeFocused();
  await field.fill("the");
  await expect(app.locator(".dk-search .dk-grid .dk-poster").first()).toBeVisible();
  await app.getByRole("button", { name: "Close search" }).click();
  await expect(sectionBtn(app, "Home")).toHaveAttribute("aria-current", "page");
});

test("Library has Downloads and what you're watching, without a duplicate profile button", async ({ app }) => {
  await sectionBtn(app, "Library").click();
  await expect(app.locator(".dk-my").getByText("Continue Watching")).toBeVisible();
  await expect(app.locator(".dk-my-dl")).toContainText("Downloads");
  await expect(app.locator(".dk-my .dk-my-head")).toHaveCount(0);
});

test("the avatar opens Profiles under it, and playing hides the page under the player", async ({ app }) => {
  await app.locator(".dk-nav").getByRole("button", { name: "Profiles" }).click();
  const profiles = app.getByRole("dialog", { name: "Profiles" });
  await expect(profiles.getByRole("button", { name: "App Settings" })).toBeVisible();
  await app.keyboard.press("Escape");
  await expect(profiles).toBeHidden();
  await app.locator(".dk-cw").first().hover();
  await app.locator(".dk-cw-play-btn").first().click();
  await expect(app.locator(".dk-main")).toBeHidden();
  const painted = await app.evaluate(() => {
    document.documentElement.dataset.player = "mpv";
    const out = [document.documentElement, document.body, document.querySelector(".dk")].filter((el) => el && getComputedStyle(el).backgroundColor !== "rgba(0, 0, 0, 0)").map((el) => el!.tagName + "." + (el as HTMLElement).className);
    delete document.documentElement.dataset.player;
    return out;
  });
  expect(painted).toEqual([]);
});

test("desk player uses Netflix chrome and edge sheets (Episodes, Audio & Subtitles, Speed, Sources, Sleep Timer)", async ({ app }) => {
  await sectionBtn(app, "Shows").click();
  await expect(app.locator(".dk-head-name")).toHaveText("Shows");
  const { dialog } = await openFirstPoster(app);
  await dialog.getByRole("button", { name: /^(Play|Resume)/ }).first().click();
  const player = app.locator(".player[data-desk-player='true']"), actions = player.locator(".dk-pl-actions");
  await expect(player).toBeVisible();
  await expect(player).toHaveAttribute("data-started", "true");
  await wakeControls(app);
  for (const el of [
    player.locator(".dk-pl-top .dk-pl-close"), player.locator(".dk-pl-top .dk-pl-title"),
    player.locator(".dk-pl-top").getByRole("button", { name: /^(Exit )?Full ?screen$/i }),
    player.locator(".dk-pl-bottom .dk-pl-actions"), actions.getByRole("button", { name: /^Crop/ }),
  ]) await expect(el).toBeVisible();

  const withSheet = async (trigger: Locator, name: string, check: (sheet: Locator) => Promise<void>) => {
    await wakeControls(app);
    await trigger.click();
    const sheet = player.getByRole("dialog", { name });
    await expect(sheet).toBeVisible();
    await check(sheet);
    await app.keyboard.press("Escape");
    await expect(sheet).toBeHidden();
  };
  await withSheet(actions.getByRole("button", { name: /^Speed/ }), "Playback Speed", async (s) => {
    await expect(s.getByRole("slider", { name: "Playback speed" })).toBeVisible();
    await s.getByRole("radio", { name: "1.25x" }).click();
  });
  await expect(actions.getByRole("button", { name: "Speed (1.25x)" })).toBeVisible();
  await withSheet(actions.getByRole("button", { name: "Audio & Subtitles" }), "Audio & Subtitles", async (s) => {
    await expect(player.locator(".dk-pl-bottom")).toHaveCSS("opacity", "1");
    await s.getByRole("button", { name: "Subtitle settings" }).click();
    await expect(s.locator(".dk-pl-style")).toBeVisible();
    await expect(s.getByRole("radiogroup", { name: "Outline", exact: true })).toBeVisible();
    await expect(player.locator(".sub-preview")).toHaveCount(0);
  });
  await withSheet(actions.getByRole("button", { name: "Episodes" }), "Episodes", async (s) => {
    await expect(s.locator(".dk-pl-ep-item").first()).toBeVisible();
    await expect(s.locator(".dk-pl-ep-play").first()).toHaveCSS("opacity", "0");
  });
  await withSheet(actions.getByRole("button", { name: "Sources" }), "Sources", async (s) => {
    await expect(s.locator(".dk-pl-src-row").first()).toBeVisible();
  });

  await wakeControls(app);
  await player.locator(".dk-pl-top").getByRole("button", { name: "Sleep Timer" }).click();
  const sleepSheet = player.getByRole("dialog", { name: "Sleep Timer" });
  await expect(sleepSheet).toBeVisible();
  await sleepSheet.getByRole("radio", { name: "15 minutes" }).click();
  await expect(sleepSheet).toBeHidden();
  await expect(player.getByRole("timer")).toBeVisible();
  await wakeControls(app);
  await player.locator(".dk-pl-top .dk-pl-close").click();
  await expect(player).toHaveCount(0);
});

test("Downloads uses clean desk layout, Library card has balanced width, and switching to Home from Downloads resets stage", async ({ app }) => {
  await sectionBtn(app, "Library").click();
  const dlCard = app.locator(".dk-my-dl");
  await expect(dlCard).toBeVisible();
  expect((await boxOf(dlCard)).width).toBeGreaterThan(app.viewportSize()!.width * 0.75);
  await dlCard.click();
  const dlPage = app.locator(".dk-dl-page");
  await expect(dlPage).toBeVisible();
  await expect(dlPage.getByRole("heading", { name: "Downloads", level: 1 })).toHaveCount(1);
  await expect(dlPage.getByRole("button", { name: "Library" })).toHaveCount(0);
  expect((await boxOf(app.locator(".dk-pushed"))).y).toBe(0);
  await expect(sections(app).locator("[aria-current='page']")).toHaveCount(0);
  await sectionBtn(app, "Home").click();
  await expect(dlPage).toHaveCount(0);
  await expect(sectionBtn(app, "Home")).toHaveAttribute("aria-current", "page");
  expect(Math.abs((await boxOf(app.locator(".dk-stage"))).x)).toBeLessThan(1);
  await expect(app.locator(".dk-stage")).toHaveCSS("opacity", "1");
});

test("season picker opens as an anchored dropdown with episode counts when fewer than 10 seasons", async ({ app }) => {
  await sectionBtn(app, "Shows").click();
  await expect(app.locator(".dk-head-name")).toHaveText("Shows");
  const { dialog } = await openFirstPoster(app), seasonBtn = dialog.locator(".dk-season").first();
  await expect(seasonBtn).toBeVisible();
  await expect(seasonBtn).toHaveAttribute("aria-haspopup", "listbox");
  await seasonBtn.click();
  const list = app.getByRole("listbox", { name: "Seasons" });
  await expect(list).toBeVisible();
  await expect(list.getByRole("option").first()).toContainText(/Episode/);
  await app.keyboard.press("Escape");
  await expect(list).toBeHidden();
  await app.keyboard.press("Escape");
});

test("desk profile handoff target resolves to visible .dk-profile-btn avatar", async ({ app }) => {
  const target = await app.evaluate(() => {
    const match = [...document.querySelectorAll<HTMLElement>(".dk-profile-btn .avatar, .navbar-profile .avatar, .tv-nav-me .avatar")].find(
      (el) => !el.closest("[inert], .dk-profile-legacy") && !el.parentElement?.closest("[aria-hidden='true']") && el.getBoundingClientRect().width > 0,
    );
    return match ? { cls: match.parentElement?.className ?? "", w: match.getBoundingClientRect().width } : null;
  });
  expect(target).not.toBeNull();
  expect(target!.cls).toContain("dk-profile-btn");
  expect(target!.w).toBeGreaterThan(20);
});

test.describe("signed in desk profile menu", () => {
  test.use({ account: true });

  test("Join Watch Party and Friends open inside the top-right Desk profile menu, never the legacy left popover", async ({ app }) => {
    const btn = app.locator(".dk-profile-btn");
    await expect(btn).toBeVisible();
    await expect(app.locator(".dk-profile-legacy")).toHaveCount(0);

    const btnBox = await boxOf(btn);
    await btn.click();

    const menu = app.locator(".dk-profiles");
    await expect(menu).toBeVisible();
    const listBox = await boxOf(menu);
    expect(Math.abs(listBox.x + listBox.width - (btnBox.x + btnBox.width))).toBeLessThan(24);

    // Join Watch Party stays inside .dk-profiles on the right side of the page.
    await menu.getByRole("button", { name: "Join Watch Party" }).click();
    await expect(app.locator(".profile-pop")).toHaveCount(0);
    await expect(menu.locator(".dk-profiles-view[data-view='join']")).toBeVisible();
    await expect(menu.getByRole("textbox", { name: "Party code" })).toBeVisible();
    const joinBox = await boxOf(menu);
    expect(Math.abs(joinBox.x + joinBox.width - (btnBox.x + btnBox.width))).toBeLessThan(24);

    // Back returns to the Desk profile menu list, still on the right side.
    await menu.getByRole("button", { name: "Back" }).click();
    await expect(app.locator(".profile-pop")).toHaveCount(0);
    await expect(menu.locator(".dk-profiles-view[data-view='list']")).toBeVisible();
    await expect(menu.getByRole("button", { name: "App Settings" })).toBeVisible();

    // Friends stays inside .dk-profiles on the right side of the page.
    await menu.getByRole("button", { name: /^Friends/ }).click();
    await expect(app.locator(".profile-pop")).toHaveCount(0);
    await expect(menu.locator(".dk-profiles-view[data-view='friends']")).toBeVisible();
    const friendsBox = await boxOf(menu);
    expect(Math.abs(friendsBox.x + friendsBox.width - (btnBox.x + btnBox.width))).toBeLessThan(24);

    // Escape goes back to the list, second Escape closes the menu.
    await app.keyboard.press("Escape");
    await expect(menu.locator(".dk-profiles-view[data-view='list']")).toBeVisible();
    await closeWith(app, "Escape", menu);
  });
});

test("switching between Desktop and TV mode (via nav button, Exit button, F10, and Settings) never crashes or leaves stale overlays", async ({ app }) => {
  const tvBtn = app.getByRole("button", { name: "TV Mode", exact: true });
  await expect(tvBtn).toBeVisible();

  // Desktop -> TV via top nav button.
  await tvBtn.click();
  await expect(app.locator(".app.tv")).toBeVisible();
  await expect(app.locator("html")).toHaveAttribute("data-tv", "true");
  await expect(app.locator("html")).toHaveAttribute("data-scheme", "dark");
  await expect(app.getByText("Something went wrong here.")).toHaveCount(0);

  // TV -> Desktop via pointer-revealed Exit TV Mode button.
  let moveAttempt = 0;
  await expect(async () => {
    const x = 280 + (moveAttempt++ % 5) * 30;
    await app.mouse.move(x, 300, { steps: 3 });
    await expect(app.locator(".app.tv")).toHaveAttribute("data-cursor", "shown", { timeout: 1500 });
  }).toPass();
  await app.getByRole("button", { name: /Exit TV Mode/ }).click();
  await expect(app.locator(".dk.app")).toBeVisible();
  await expect(app.locator("html")).not.toHaveAttribute("data-tv", "true");
  await expect(app.getByText("Something went wrong here.")).toHaveCount(0);

  // Desktop -> TV via F10 shortcut, then TV -> Desktop via TV side menu.
  await app.keyboard.press("F10");
  await expect(app.locator(".app.tv")).toBeVisible();
  await app.getByRole("button", { name: "Menu", exact: true }).click();
  await app.getByRole("dialog", { name: "Menu" }).getByRole("button", { name: /Desktop Mode/ }).click();
  await expect(app.locator(".dk.app")).toBeVisible();

  // Desktop -> TV from Settings → Controls closes Settings cleanly and doesn't reopen it on return.
  await app.locator(".dk-profile-btn").click();
  await app.locator(".dk-profiles").getByRole("button", { name: "App Settings" }).click();
  const settings = app.getByRole("dialog", { name: /^Settings/ });
  await expect(settings).toBeVisible();
  await settings.getByRole("button", { name: "Controls & TV", exact: true }).click();
  await settings.getByRole("button", { name: "Open TV Mode", exact: true }).click();
  await expect(app.locator(".app.tv")).toBeVisible();
  await expect(settings).toHaveCount(0);

  await app.keyboard.press("F10");
  await expect(app.locator(".dk.app")).toBeVisible();
  await expect(settings).toHaveCount(0);
  await expect(app.getByText("Something went wrong here.")).toHaveCount(0);
});
