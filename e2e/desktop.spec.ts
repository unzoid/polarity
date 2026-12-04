import { deflateRawSync } from "node:zlib";
import type { Locator, Page } from "@playwright/test";
import {
  backPlace, barOverlaps, boxOf, captureClipboard, card, clock, closeSettings, closeWith, deepLink,
  expect, expectPlayer, failAnimeHome, initStorage, labelShowsWhole, mockAnimeGenreBrowse, nav,
  openAnime, openProfileMenu, openSettings, openTitle, partySurfaces, playTitle, pressKeys, readPrefs,
  seedStorage, serveYouTube, TALL_LABELS, tauriInvoke, test, torrentOpens, wakeControls,
} from "./fixtures";
import { serveAnimeMock } from "./anilistMock";
import { serveMedia } from "./media";
import { FRANCHISE, franchiseMedia, franchiseZip, GAP_ANIME, longAnimeMedia, longAnimeZip, SAGA, sagaMedia, sagaZip, SHORT_ANIME } from "../src/lib/platform/fake/longAnime";

// Desktop layout (also run in WebKit on CI). Titles come from src/lib/platform/fake/fixtures.ts.

type DiscordEvent = { details: string; state?: string; end?: number; image?: string; buttons?: { label: string; url: string }[]; join?: { party: string; secret: string; size: [number, number]; ask: boolean } } | null;
const discordSent = (page: Page) => page.evaluate(() => ((window as { __discord?: unknown[] }).__discord ?? []) as DiscordEvent[]);
const firstPlayableEp = (app: Page) => app.locator(".episode-card:has(.episode-card-main:not([disabled]))").first();
const playGlassOrchard = (app: Page) => playTitle(app, "Movies", "The Glass Orchard");
const titleVisible = (app: Page, name: string) => app.getByRole("heading", { level: 1, name }).or(app.getByRole("img", { name })).first();
const openPlayerControl = async (app: Page, name: string) => { await wakeControls(app); await app.getByRole("button", { name, exact: true }).click(); };
const openPlayerMore = async (app: Page, player: Locator) => { await wakeControls(app); await player.getByRole("button", { name: "More" }).click(); };
const openChooseSource = async (app: Page) => {
  await openTitle(app, "Movies", "The Glass Orchard");
  await app.getByRole("button", { name: "More actions" }).click();
  await app.getByRole("button", { name: "Choose source", exact: true }).click();
};
const downloadFirstEpisode = async (app: Page) => {
  await openTitle(app, "Series", "Fieldwork");
  const ep = firstPlayableEp(app);
  await ep.getByRole("button", { name: "Download Episode" }).click();
  await app.locator(".sheet .stream-row").first().click();
  return ep;
};
const watchPartyLink = async (app: Page, url: string) => {
  await openProfileMenu(app, "Join Watch Party");
  await app.getByRole("textbox", { name: "Video link" }).fill(url);
  await app.getByRole("button", { name: "Watch", exact: true }).click();
};

test("home shows the hero, Continue Watching and rows", async ({ app }) => {
  await expect(app.getByRole("button", { name: "Watch Now" })).toBeVisible();
  await expect(app.getByText("Continue Watching")).toBeVisible();
  await expect(app.getByText("32m left")).toBeVisible();
});

test("the featured carousel's active dot fills with a round end (#33)", async ({ app }) => {
  const fill = app.locator(".hero-dot-fill");
  await expect(fill).toHaveCount(1);
  const style = await fill.evaluate((el) => {
    const [a] = el.getAnimations();
    a.pause();
    a.currentTime = Number(a.effect!.getComputedTiming().duration) / 2;
    const s = getComputedStyle(el), clip = getComputedStyle(el.parentElement!);
    return { transform: s.transform, width: el.getBoundingClientRect().width, clipPath: s.clipPath, overflow: clip.overflow, radius: clip.borderRadius };
  });
  const m = style.transform.match(/^matrix\(1, 0, 0, 1, (-?[\d.]+), 0\)$/);
  expect(m, style.transform).not.toBeNull();
  expect(Number(m![1])).toBeCloseTo(-style.width / 2, 0);
  expect([style.clipPath, style.overflow]).toEqual(["none", "hidden"]);
  expect(style.radius).not.toBe("0px");
});

test("each section opens", async ({ app }) => {
  for (const section of ["Series", "Movies", "Library"]) {
    await nav(app, section);
    await expect(app.getByRole("heading", { level: 1, name: section })).toBeVisible();
  }
  await failAnimeHome(app);
  await nav(app, "Anime");
  await expect(app.getByText("Couldn't load anime catalogs. Check your connection and try again.")).toBeVisible();
  await expect(app.getByRole("button", { name: "Try again" })).toBeVisible();
  await nav(app, "Movies");
  await app.getByRole("radio", { name: "Top Rated" }).click();
  await expect(app.getByRole("radio", { name: "Top Rated" })).toBeChecked();
  await expect(card(app, "Night Ferry")).toBeVisible();
});

test("the Calendar is in the profile menu only while it isn't a navbar tab (#92)", async ({ app }) => {
  const navBar = app.getByRole("navigation", { name: "Primary" });
  const profile = app.getByRole("button", { name: /^Profile/ });
  const popCal = app.locator(".profile-pop").getByRole("button", { name: "Calendar", exact: true });
  await expect(navBar.getByRole("button", { name: "Calendar", exact: true })).toHaveCount(0);
  await profile.click();
  await expect(popCal).toBeVisible();
  await app.locator(".profile-pop").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = app.getByRole("dialog", { name: /^Settings/ });
  for (const s of ["Browsing", "Home & Title Pages"]) await settings.getByRole("button", { name: s, exact: true }).click();
  await settings.getByRole("switch", { name: /^Show the Calendar/ }).click();
  await closeSettings(settings);
  await expect(navBar.getByRole("button", { name: "Calendar", exact: true })).toBeVisible();
  await profile.click();
  await expect(app.locator(".profile-pop").getByRole("button", { name: "Settings", exact: true })).toBeVisible();
  await expect(popCal).toHaveCount(0);
});

test("search finds movies and series", async ({ app }) => {
  await app.getByRole("button", { name: "Search", exact: true }).click();
  await app.keyboard.type("orchard");
  await expect(card(app, "The Glass Orchard")).toBeVisible();
  await expect(card(app, "Orchard House")).toBeVisible();
  await expect(card(app, "Northbound")).toHaveCount(0);
  await app.getByRole("button", { name: "Clear search" }).click();
  await expect(app.getByRole("textbox", { name: "Search" })).toHaveValue("");
});

test("an anime genre leads with its anime; a shared genre's anime sits with the genre rows; a title search is unchanged (#338)", async ({ app }) => {
  await mockAnimeGenreBrowse(app, SHORT_ANIME);
  const titles = app.locator(".search-rows .row-title");
  await app.getByRole("button", { name: "Search", exact: true }).click();
  await app.locator(".search-suggest").getByRole("button", { name: "Slice of Life", exact: true }).click();
  await expect(titles.first()).toHaveText("Popular Slice of Life Anime");
  await app.getByRole("textbox", { name: "Search" }).fill("Action");
  await expect(titles.filter({ hasText: "Popular Action Anime" })).toBeVisible();
  await expect(titles.filter({ hasText: "Popular Action Series" })).toBeVisible();
  const shown = await titles.allTextContents();
  expect(shown.slice(0, 3)).toEqual(["Popular Action Movies", "Popular Action Series", "Popular Action Anime"]);
  for (const t of shown.slice(3)) expect(t).not.toMatch(/^Popular /);
  await app.getByRole("textbox", { name: "Search" }).fill("orchard");
  await expect(card(app, "The Glass Orchard")).toBeVisible();
  await expect(titles.nth(0)).toHaveText("Movies");
  await expect(titles.nth(1)).toHaveText("Series");
});

test("search leaves out titles that can't play and have nothing to show; an artless film and an announced series stay (#337)", async ({ app }) => {
  await app.route("https://media.example.com/**", (route) => route.fulfill({ status: 404, body: "" }));
  await app.getByRole("button", { name: "Search", exact: true }).click();
  await app.keyboard.type("quillmoor");
  await expect(card(app, "Quillmoor Crossing")).toBeVisible();
  await expect(card(app, "Quillmoor Announced")).toBeVisible();
  await expect(card(app, "Quillmoor Bare")).toHaveCount(0);
  await expect(card(app, "Quillmoor Blank")).toHaveCount(0);
});

test("a title page adds to and removes from the Library", async ({ app }) => {
  await openTitle(app, "Movies", "Northbound");
  await expect(app.getByRole("heading", { level: 1, name: "Northbound" })).toBeVisible();
  await expect(app.getByText("Ines Marchetti").first()).toBeVisible();
  await app.getByRole("button", { name: "Add to Library" }).click();
  await expect(app.getByRole("button", { name: "Remove from Library" })).toHaveAttribute("aria-pressed", "true");
  await nav(app, "Library");
  await expect(card(app, "Northbound")).toBeVisible();
  await card(app, "Northbound").click();
  await app.getByRole("button", { name: "Remove from Library" }).click();
  await expect(app.getByRole("button", { name: "Add to Library" })).toBeVisible();
  await nav(app, "Library");
  await expect(app.getByRole("heading", { level: 1, name: "Library" })).toBeVisible();
  await expect(card(app, "Northbound")).toHaveCount(0);
});

test("season tabs show a name's descenders and accents whole (#353)", async ({ app }) => {
  await openTitle(app, "Series", "Fieldwork");
  const tab = app.locator(".seasons-bar .segmented-active .segmented-item").first();
  await expect(tab).toBeVisible();
  for (const name of TALL_LABELS) expect(await labelShowsWhole(tab, name), name).toBe(true);
});

test("a wheel turn down a show's page lands its season tabs below the navbar's blur (#20)", async ({ app }) => {
  await openTitle(app, "Series", "Fieldwork");
  await expect(app.getByRole("heading", { level: 1, name: "Fieldwork" })).toBeVisible();
  const tabs = app.locator(".seasons-bar");
  await expect(tabs).toBeVisible();
  await app.locator(".detail-hero").hover();
  await app.mouse.wheel(0, 120);
  let last = NaN;
  await expect.poll(async () => { const y = (await boxOf(tabs)).y; const still = y === last; last = y; return still; }, { intervals: [300] }).toBe(true);
  const band = await boxOf(app.locator(".navbar-fade"));
  expect(last).toBeLessThan(400);
  expect(last).toBeGreaterThanOrEqual(band.y + band.height);
  await app.locator(".episode-card-main:not([disabled])").first().click();
  await closeWith(app, "Escape", await expectPlayer(app));
  expect((await boxOf(tabs)).y).toBe(last);
});

test("an episode's Sources and Download buttons show alike, quietly, only while the card is pointed at or focused (#18, #79)", async ({ app }) => {
  await openTitle(app, "Series", "Fieldwork");
  const ep = firstPlayableEp(app);
  await expect(ep).toBeVisible();
  await app.mouse.move(0, 0);
  const look = (sel: string) =>
    ep.locator(sel).evaluate((b) => {
      const s = getComputedStyle(b);
      return { opacity: s.opacity, alpha: Number(/rgba?\(([^)]+)\)/.exec(s.backgroundColor)?.[1].split(",")[3] ?? 1), color: s.color, size: b.getBoundingClientRect().width };
    });
  await expect.poll(() => look(".episode-sources").then((l) => l.opacity)).toBe("0");
  expect((await look(".episode-download")).opacity).toBe("0");
  await ep.hover();
  await expect.poll(() => look(".episode-sources").then((l) => l.opacity)).toBe("1");
  const [sources, download] = [await look(".episode-sources"), await look(".episode-download")];
  expect(sources).toEqual(download);
  expect(sources.color).toBe("rgb(255, 255, 255)");
  expect(sources.alpha).toBeGreaterThanOrEqual(0.4);
  expect(sources.alpha).toBeLessThan(0.55);
  expect(sources.size).toBe(32);
  await app.mouse.move(0, 0);
  await expect.poll(() => look(".episode-sources").then((l) => l.opacity)).toBe("0");
  await ep.locator(".episode-card-main").focus();
  await pressKeys(app, "Shift+Tab", "Tab");
  await expect.poll(() => look(".episode-sources").then((l) => l.opacity)).toBe("1");
  expect(await ep.locator(".episode-sources").evaluate((b) => b.getBoundingClientRect().width - 2 * parseFloat(getComputedStyle(b, "::after").top))).toBe(44);
});

test("a downloaded episode offers Show in Folder and Delete as buttons, and Play takes the download (#25)", async ({ app }) => {
  const ep = await downloadFirstEpisode(app);
  await expect(app.locator(".sheet")).toHaveCount(0);
  const reveal = ep.getByRole("button", { name: "Show Downloaded Episode in Folder" });
  const del = ep.getByRole("button", { name: "Delete Downloaded Episode" });
  await expect(reveal).toBeVisible();
  await expect(del).toBeVisible();
  await expect(ep.locator("[aria-haspopup]")).toHaveCount(0);
  const [r, d, s] = await Promise.all([reveal, del, ep.locator(".episode-sources")].map(boxOf));
  expect(r.x + r.width).toBeLessThanOrEqual(d.x);
  expect(d.x + d.width).toBeLessThanOrEqual(s.x);
  await ep.locator(".episode-card-main").click();
  await expect(app.locator(".player video")).toHaveAttribute("src", /\/downloads\/.+\.mkv$/);
  await closeWith(app, "Escape", app.locator(".player"));
  await del.click();
  await ep.getByRole("button", { name: "Click again to delete the downloaded episode" }).click();
  await expect(ep.getByRole("button", { name: "Download Episode" })).toBeVisible();
});

test("a movie plays in the built-in player, pauses and closes", async ({ app }) => {
  const player = await playGlassOrchard(app);
  await expect(app.getByRole("button", { name: "Pause" })).toBeVisible();
  const first = await clock(app);
  await expect.poll(() => clock(app), { timeout: 8000 }).not.toBe(first);
  await app.keyboard.press(" ");
  await expect(app.getByRole("button", { name: "Play", exact: true })).toBeVisible();
  const paused = await clock(app);
  await app.waitForTimeout(1500);
  expect(await clock(app)).toBe(paused);

  const tracksButton = app.getByRole("button", { name: "Subtitles & Audio", exact: true });
  await wakeControls(app);
  await tracksButton.click();
  const overlay = app.locator(".options-overlay[data-open=true]");
  await expect(overlay).toHaveAttribute("data-place", "dock");
  await expect(tracksButton).toHaveAttribute("aria-expanded", "true");
  await expect(player.locator(".player-bottom")).toHaveCSS("opacity", "1");
  const [menu, button, timeline] = await Promise.all([boxOf(overlay.locator(".options-columns")), boxOf(tracksButton), boxOf(player.locator(".player-timeline"))]);
  expect(Math.abs(menu.x + menu.width - (button.x + button.width))).toBeLessThan(1);
  expect(menu.y + menu.height).toBeLessThanOrEqual(timeline.y);
  const [audio, subs] = await Promise.all([0, 1].map((i) => boxOf(app.locator(".options-column").nth(i))));
  await app.mouse.click((audio.x + audio.width + subs.x) / 2, audio.y + 40);
  await expect(overlay).toBeVisible();

  const subsView = app.getByRole("radiogroup", { name: "Subtitles view" });
  await subsView.getByRole("radio", { name: "Style" }).click();
  const cueSize = () => app.locator(".sub-preview-text").evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
  await expect.poll(cueSize).toBeCloseTo(1440 * 0.03, 1);
  await app.setViewportSize({ width: 1000, height: 700 });
  await expect.poll(cueSize).toBeCloseTo(30, 1);
  const line = await boxOf(app.locator(".sub-preview"));
  const dockBottom = parseFloat(await overlay.evaluate((el) => getComputedStyle(el).getPropertyValue("--dock-bottom")));
  expect(Math.abs(line.y + line.height - (700 - dockBottom - 72))).toBeLessThan(1);
  await app.setViewportSize({ width: 1440, height: 900 });
  await subsView.getByRole("radio", { name: "Tracks" }).click();
  await app.mouse.click(300, 300);
  await expect(app.locator(".options-overlay")).toHaveCount(0);
  await expect(app.getByRole("button", { name: "Play", exact: true })).toBeVisible();
  await tracksButton.click();
  await expect(overlay).toBeVisible();
  await tracksButton.click();
  await expect(app.locator(".options-overlay")).toHaveCount(0);

  await openPlayerControl(app, "Sources");
  for (const width of [1440, 1100]) {
    await app.setViewportSize({ width, height: 900 });
    const [filters, list] = await Promise.all([boxOf(app.locator(".srcf-filters")), boxOf(app.locator(".options-column[data-size=wide] .options-list"))]);
    expect(filters.x + filters.width).toBeLessThanOrEqual(list.x + list.width);
  }
  await pressKeys(app, "Escape", "Escape");
  await expect(player).toHaveCount(0);
});

test("Back is the same button in the same spot on a title page and in the player, at every width (#348)", async ({ app }) => {
  await openTitle(app, "Movies", "The Glass Orchard");
  for (const width of [1600, 1100, 800]) {
    await app.setViewportSize({ width, height: 900 });
    const onPage = await backPlace(app, "navbar");
    await app.getByRole("button", { name: "Play", exact: true }).click();
    const player = await expectPlayer(app);
    await player.hover();
    expect(await backPlace(app, "player"), `at ${width}px`).toBe(onPage);
    const tipId = await player.getByRole("button", { name: "Back", exact: true }).getAttribute("aria-describedby");
    expect(tipId).toBeTruthy();
    const tip = app.locator(`[id="${tipId}"]`);
    await expect(tip.locator(".ui-tip-text")).toHaveText("Back");
    await expect(tip.locator(".ui-tip-key")).toHaveText("Esc");
    await closeWith(app, "Escape", player);
    expect(await backPlace(app, "navbar"), `back on the page at ${width}px`).toBe(onPage);
  }
});

test("the player's crop item and Z switch Fit and Fill window, say which, and remember it (#183, #330)", async ({ app }) => {
  const player = await playGlassOrchard(app);
  const crop = async () => { await openPlayerMore(app, player); return app.getByRole("menuitemcheckbox", { name: /^Crop:/ }); };
  const video = player.locator(".player-video");
  await player.hover();
  const item = await crop();
  await expect(item).toHaveAccessibleName(/^Crop: Fit( |$)/);
  await expect(video).toHaveCSS("object-fit", "contain");
  await item.click();
  await expect(item).toHaveAccessibleName(/^Crop: Fill window( |$)/);
  await app.keyboard.press("Escape");
  await expect(player.getByText("Fill window", { exact: true })).toBeVisible();
  await expect(video).toHaveCSS("object-fit", "cover");
  await player.getByRole("button", { name: "Back", exact: true }).click();
  await expect(player).toHaveCount(0);
  await app.getByRole("button", { name: "Play", exact: true }).click();
  await expectPlayer(app);
  await expect(video).toHaveCSS("object-fit", "cover");
  await app.keyboard.press("z");
  await expect(video).toHaveCSS("object-fit", "contain");
  await expect(player.getByText("Fit", { exact: true })).toBeVisible();
  await expect(await crop()).toHaveAccessibleName(/^Crop: Fit( |$)/);
});

test("a dev build's player copies its watch log: what played, sought and showed the controls, with hosts and no links (#424)", async ({ app }) => {
  const readCopied = await captureClipboard(app);
  const player = await playGlassOrchard(app);
  await app.keyboard.press("ArrowRight");
  await expect(player).toHaveAttribute("data-chrome", "false", { timeout: 6000 });
  await app.mouse.move(300, 300);
  await app.mouse.move(310, 310);
  await expect(player).toHaveAttribute("data-chrome", "true");
  await player.getByRole("button", { name: "More" }).click();
  await app.getByRole("menuitem", { name: "Copy Watch Log" }).click();
  await expect(player.getByText("Watch log copied")).toBeVisible();
  const log = await readCopied(), lines = log.split("\n");
  expect(lines[0]).toBe("Polarity watch log");
  expect(lines[1]).toMatch(/· player: html$/);
  for (const line of [/ player opened$/, / source: direct file \(\.mp4\) on media\.example, html$/, / play$/, / seek by the viewer: \+10 s$/, / seeking to /, / controls hidden: time$/, / controls shown: pointer$/])
    expect(lines.some((l) => line.test(l)), `${line} in\n${log}`).toBe(true);
  expect(log).toMatch(/\n\+ +\d+\.\d{3} +0:00:\d\d\.\d  seek by the viewer/);
  expect(log).not.toMatch(/https?:\/\//);
});

test("the player's focus ring shows for Tab, never for a click or the clicked button's shortcut, and hides with the controls (#329)", async ({ app }) => {
  const player = await playGlassOrchard(app);
  const fill = player.locator(".player-dock").getByRole("button", { name: /^(Mute|Unmute)$/ });
  const ring = (el: Locator) => expect.poll(() => el.evaluate((e) => getComputedStyle(e).outlineStyle !== "none" && getComputedStyle(e).outlineColor !== "rgba(0, 0, 0, 0)"));
  await player.hover();
  await fill.click();
  await expect(fill).toBeFocused();
  await ring(fill).toBe(false);
  await app.keyboard.press("m");
  await expect(fill).toHaveAccessibleName("Mute");
  await expect(fill).toBeFocused();
  await ring(fill).toBe(false);
  await app.keyboard.press("Shift+Tab");
  const reached = player.locator(":focus");
  await ring(reached).toBe(true);
  await app.mouse.move(300, 300);
  await expect(player).toHaveAttribute("data-chrome", "false", { timeout: 6000 });
  await expect(player.locator(".player-bottom")).toHaveCSS("opacity", "0");
  await app.keyboard.press("Shift");
  await expect(player).toHaveAttribute("data-chrome", "true");
  await expect(reached).toBeFocused();
  await ring(reached).toBe(true);
  await fill.click();
  await expect(fill).toBeFocused();
  await ring(fill).toBe(false);
});

test("the player steps one frame at a time with , and .,and the frame number stays once the controls hide (#243, #273, #346)", async ({ app }) => {
  const player = await playGlassOrchard(app);
  const buttons = app.getByRole("button", { name: /one frame/ });
  await expect(buttons).toHaveCount(0);
  await app.waitForTimeout(1200);
  await app.keyboard.press(".");
  await expect(app.getByRole("button", { name: "Play", exact: true })).toBeVisible();
  await expect(buttons).toHaveCount(0);
  const frame = async () => Number((await clock(app))?.match(/Frame (\d+)/)?.[1] ?? NaN);
  await expect.poll(frame).toBeGreaterThan(0);
  const start = await frame();
  for (const [key, expected] of [[".", start + 1], [",", start], [",", start - 1]] as const) {
    await app.keyboard.press(key);
    await expect.poll(frame).toBe(expected);
  }
  const label = app.locator(".player-frame-label");
  await expect(player).toHaveAttribute("data-chrome", "false", { timeout: 6000 });
  await expect(label).toHaveText(`Frame ${start - 1}`);
  await expect(label).toHaveCSS("opacity", "1");
  await app.mouse.move(300, 300);
  await expect(player).toHaveAttribute("data-chrome", "true");
  await expect(label).toHaveCSS("opacity", "0");
  await expect.poll(frame).toBe(start - 1);
  await expect(app.getByRole("button", { name: "Play", exact: true })).toBeVisible();
  await app.keyboard.press(".");
  await expect.poll(frame).toBe(start);
  await app.keyboard.press(" ");
  await expect.poll(() => clock(app)).not.toContain("Frame");
  await expect(label).toHaveCount(0);
});

test("the Skip Intro button sits in the same place with the controls hidden and shown, and skips on the first click (#331)", async ({ app }) => {
  await initStorage(app, { "polar.fakeIntro": "1" });
  const player = await playGlassOrchard(app);
  const skip = app.locator(".skip-button");
  await expect(skip).toHaveAttribute("data-visible", "true");
  await expect(player).toHaveAttribute("data-chrome", "false", { timeout: 6000 });
  await expect(skip).toHaveAttribute("data-visible", "true");
  await expect(skip).toHaveCSS("opacity", "1");
  const alone = await boxOf(skip);
  await app.mouse.move(alone.x - 200, alone.y - 100);
  await expect(player).toHaveAttribute("data-chrome", "true");
  await expect.poll(async () => (await skip.boundingBox())?.y).toBe(alone.y);
  expect(await skip.boundingBox()).toEqual(alone);
  expect(alone.y + alone.height).toBeLessThanOrEqual((await boxOf(app.locator(".player-timeline"))).y);
  await app.mouse.click(alone.x + alone.width / 2, alone.y + alone.height / 2);
  await expect(skip).toHaveAttribute("data-segment", "false");
});

test("with an AirPlay receiver around, the player sends the video to it and back (#19)", async ({ app }) => {
  await app.addInitScript(() => {
    (window as unknown as Record<string, unknown>).WebKitPlaybackTargetAvailabilityEvent = class extends Event {};
    const wireless = new WeakSet<HTMLMediaElement>(), add = HTMLMediaElement.prototype.addEventListener;
    HTMLMediaElement.prototype.addEventListener = function (this: HTMLMediaElement, type: string, ...rest: unknown[]) {
      (add as (...a: unknown[]) => void).call(this, type, ...rest);
      if (type === "webkitplaybacktargetavailabilitychanged") setTimeout(() => this.dispatchEvent(Object.assign(new Event(type), { availability: "available" })), 50);
    } as typeof add;
    Object.defineProperty(HTMLMediaElement.prototype, "webkitCurrentPlaybackTargetIsWireless", { get() { return wireless.has(this); } });
    Object.defineProperty(HTMLMediaElement.prototype, "webkitShowPlaybackTargetPicker", {
      value(this: HTMLMediaElement) {
        if (wireless.has(this)) wireless.delete(this); else wireless.add(this);
        this.dispatchEvent(new Event("webkitcurrentplaybacktargetiswirelesschanged"));
      },
    });
  });
  await app.reload();
  await playGlassOrchard(app);
  const airplay = app.locator(".player-dock").getByRole("button", { name: "AirPlay" });
  await expect(airplay).toBeVisible();
  await wakeControls(app);
  await airplay.click();
  await expect(app.getByText("Playing on AirPlay")).toBeVisible();
  await expect(airplay).toHaveAttribute("aria-pressed", "true");
  await app.keyboard.press(" ");
  await expect(app.getByRole("button", { name: "Play", exact: true })).toBeVisible();
  await app.locator(".player-casting").getByRole("button", { name: "AirPlay" }).click();
  await expect(app.getByText("Playing on AirPlay")).toHaveCount(0);
  await expect(airplay).toHaveAttribute("aria-pressed", "false");
});

test("settings change and stay changed", async ({ app }) => {
  let settings = await openSettings(app, "Skipping");
  const skip = settings.getByRole("switch", { name: /^Skip intros/ });
  await expect(skip).not.toBeChecked();
  await skip.click();
  await expect(skip).toBeChecked();
  await closeSettings(settings);
  settings = await openSettings(app, "Skipping");
  await expect(settings.getByRole("switch", { name: /^Skip intros/ })).toBeChecked();
  await settings.getByRole("button", { name: "Appearance", exact: true }).click();
  await expect(settings.getByRole("heading", { level: 2, name: /Appearance/ }).first()).toBeVisible();
  await closeWith(app, "Escape", settings);
});

test("a settings search result is highlighted once, not again when its page or Settings comes back (#341)", async ({ app }) => {
  await app.evaluate(() => {
    const w = window as unknown as { searchHits: number };
    w.searchHits = 0;
    new MutationObserver((rs) => { for (const r of rs) if ((r.target as Element).hasAttribute("data-search-hit")) w.searchHits++; })
      .observe(document.body, { subtree: true, attributes: true, attributeFilter: ["data-search-hit"] });
  });
  const marks = () => app.evaluate(() => (window as unknown as { searchHits: number }).searchHits);
  const settings = await openSettings(app), hits = settings.locator("[data-search-hit]"), skip = settings.getByRole("switch", { name: /^Skip intros/ });
  const find = async () => {
    await settings.getByRole("combobox", { name: "Search settings" }).fill("Skip intros");
    await app.keyboard.press("Enter");
    await expect(hits).toHaveCount(1);
    return marks();
  };
  const noNewMark = async (before: number) => { await expect(skip).toBeVisible(); await app.waitForTimeout(300); expect(await marks()).toBe(before); };

  let before = await find();
  for (const s of ["Appearance", "Playback", "Skipping"]) await settings.getByRole("button", { name: s, exact: true }).click();
  await noNewMark(before);
  before = await find();
  await closeSettings(settings);
  await openSettings(app, "Skipping");
  await noNewMark(before);
  await find();
  await expect(hits).toHaveCount(0, { timeout: 3000 });
});

test("Settings → Sources has the torrent limits, kept on this device (#47)", async ({ app }) => {
  let settings = await openSettings(app, "Sources");
  await expect(settings.getByRole("heading", { name: "Torrent Sources" })).toBeVisible();
  for (const label of ["Torrent cache limit", "Torrent download limit"]) await expect(settings.getByText(label)).toBeVisible();
  await expect(settings.getByRole("textbox", { name: "Torrent upload limit" })).toHaveValue("4");
  await expect(settings.getByRole("textbox", { name: "Torrent download limit" })).toHaveValue("");
  await expect(settings.getByRole("switch", { name: /^Explain torrent playback first/ })).toBeChecked();
  const sharing = settings.getByRole("switch", { name: /^Keep sharing after playback/ });
  await expect(sharing).not.toBeChecked();
  await sharing.click();
  await expect(sharing).toBeChecked();
  await closeWith(app, "Escape", settings);
  settings = await openSettings(app, "Sources");
  await expect(settings.getByRole("switch", { name: /^Keep sharing after playback/ })).toBeChecked();
  expect((await readPrefs(app)).torrentKeepSharing).toBe(true);
});

test("the first torrent source shows a notice once: Cancel plays nothing, Play goes on and it doesn't come back (#137)", async ({ app }) => {
  await initStorage(app, { "polar.fakeTorrents": "1" });
  const play = async () => { await openTitle(app, "Movies", "The Glass Orchard"); await app.getByRole("button", { name: "Play", exact: true }).click(); };
  const notice = app.getByRole("dialog", { name: "Torrent playback" }), player = app.locator(".player");

  await play();
  await expect(notice).toBeVisible();
  await expect(notice).toContainText("from your add-on");
  await expect(notice.getByRole("textbox", { name: "Upload limit" })).toHaveValue("4");
  await notice.getByRole("button", { name: "Cancel" }).click();
  await expect(player).toHaveCount(0);
  expect(await torrentOpens(app)).toBe(0);

  await play();
  await notice.getByRole("button", { name: "Play", exact: true }).click();
  await expect(notice).toHaveCount(0);
  await expect.poll(() => torrentOpens(app)).toBeGreaterThanOrEqual(1);
  expect((await readPrefs(app)).torrentNotice).toBe(false);
  await closeWith(app, "Escape", player);

  const before = await torrentOpens(app);
  await play();
  await expect.poll(() => torrentOpens(app)).toBeGreaterThan(before);
  await expect(notice).toHaveCount(0);
});

test("a source list marks its first links ready or not ready, checked ahead of time (#21)", async ({ app }) => {
  await openChooseSource(app);
  const ready = app.locator('.stream-row[data-ready="yes"]'), notReady = app.locator('.stream-row[data-ready="no"]');
  await expect(ready.first()).toContainText("Ready · starts in 0.4 s");
  await expect(ready.first().locator(".stream-lead svg")).toBeVisible();
  await expect(ready.first()).toHaveAttribute("title", /^Ready to play: this link answered with the video in 0\.4 s/);
  await expect(ready).toHaveCount(3);
  await expect(notReady).toHaveCount(1);
  await expect(notReady).toContainText("Not ready at the source");
  expect(await notReady.locator(".stream-text").evaluate((e) => getComputedStyle(e).opacity)).toBe("0.5");
  await expect(app.locator(".stream-row").last()).not.toHaveAttribute("data-ready");
});

test("the player's Sources panel marks the same links (#21)", async ({ app }) => {
  await playGlassOrchard(app);
  await openPlayerControl(app, "Sources");
  const sources = app.getByRole("radiogroup", { name: "Sources" });
  await expect(sources.locator('[data-ready="yes"]')).toHaveCount(3);
  await expect(sources.locator('[data-ready="no"]')).toContainText("Not ready at the source");
  await expect(sources.locator('[data-ready="yes"]').nth(1).locator(".options-check svg")).toBeVisible();
  await expect(sources.locator('[data-ready="yes"]').nth(1)).toContainText("Ready · starts in 0.4 s");
});

test("resuming goes on with the saved source only while the add-ons still offer it (#394)", async ({ app }) => {
  const save = (url: string) =>
    tauriInvoke(app, "progress_save", { progress: { metaId: "tt9100000", videoId: "tt9100000", type: "movie", name: "The Glass Orchard", stream: { url }, position: 30, duration: 90, updatedAt: Date.now() } });
  const resume = async () => { await openTitle(app, "Movies", "The Glass Orchard"); await app.getByRole("button", { name: /^(Resume|Play)$/ }).first().click(); };
  const video = app.locator(".player video");
  await save("https://media.example/elsewhere.mp4");
  await resume();
  await expect(video).toHaveAttribute("src", /^https:\/\/media\.example\/\d\.mp4$/);
  await closeWith(app, "Escape", await expectPlayer(app));
  await save("https://media.example/2.mp4");
  await resume();
  await expect(video).toHaveAttribute("src", "https://media.example/2.mp4");
});

test("a source picked in the player's Sources panel plays, while playing and while another is starting (#393)", async ({ app }) => {
  await app.route((url) => url.host === "media.example" && /\/[34]\.mp4$/.test(url.pathname), () => {});
  const player = await playGlassOrchard(app), video = app.locator(".player video");
  const sources = app.getByRole("radiogroup", { name: "Sources" });
  const quick = () => sources.locator('[role="radio"][aria-checked="false"]').filter({ hasNotText: "Open Mirror" }).first();

  const playing = await video.getAttribute("src");
  await openPlayerControl(app, "Sources");
  await quick().click();
  await expect(video).not.toHaveAttribute("src", playing!);
  await expect(player).toHaveAttribute("data-started", "true");

  await openPlayerControl(app, "Sources");
  await sources.getByRole("radio", { name: /Open Mirror/ }).first().click();
  await expect(video).toHaveAttribute("src", /\/[34]\.mp4/);
  await expect(player).not.toHaveAttribute("data-started", "true");
  await app.keyboard.press("o");
  await expect(sources).toBeVisible();
  await quick().click();
  await expect(video).not.toHaveAttribute("src", /\/[34]\.mp4/);
  await expect(player).toHaveAttribute("data-started", "true");
});

test("a torrent source picked after one failed is tried, and so is the failed one picked again (#393)", async ({ app }) => {
  await initStorage(app, { "polar.fakeTorrents": "1", "polar.prefs": { torrentNotice: false } });
  await openTitle(app, "Movies", "The Glass Orchard");
  await app.getByRole("button", { name: "Play", exact: true }).click();
  const choose = app.getByRole("button", { name: "Choose Another Source" });
  await expect(choose).toBeVisible();
  expect(await torrentOpens(app)).toBeGreaterThan(0);
  const sources = app.getByRole("radiogroup", { name: "Sources" });
  for (const [n, key] of [[1, false], [0, false], [0, false], [1, true]] as const) {
    const before = await torrentOpens(app);
    await choose.click();
    await expect(sources).toBeVisible();
    if (key) { await sources.getByRole("radio").nth(n).focus(); await app.keyboard.press("Enter"); }
    else await sources.getByRole("radio").nth(n).click();
    await expect.poll(() => torrentOpens(app)).toBe(before + 1);
    if (!key) await expect(choose).toBeVisible();
  }
});

test("while a downloaded episode plays, its copy is the first source and picking it goes back to the file (#23)", async ({ app }) => {
  const ep = await downloadFirstEpisode(app);
  await expect(ep.getByRole("button", { name: "Delete Downloaded Episode" })).toBeVisible();
  await ep.locator(".episode-card-main").click();
  const video = app.locator(".player video"), sources = app.getByRole("radiogroup", { name: "Sources" });
  await expect(video).toHaveAttribute("src", /\/downloads\/.+\.mkv$/);
  const open = async () => { await openPlayerControl(app, "Sources"); await expect(sources).toBeVisible(); };
  await open();
  const copy = sources.getByRole("radio").first();
  await expect(copy).toContainText("Downloaded copy");
  await expect(copy).toContainText("On this device");
  await expect(copy).toHaveAttribute("aria-checked", "true");
  await sources.getByRole("radio").nth(2).click();
  await expect(video).toHaveAttribute("src", /^https:\/\/media\.example\//);
  await open();
  await expect(copy).toHaveAttribute("aria-checked", "false");
  await copy.click();
  await expect(video).toHaveAttribute("src", /\/downloads\/.+\.mkv$/);
});

test("a Stremio export is read, previewed and imported; its add-ons are only listed (#12)", async ({ app }) => {
  const file = {
    addons: { addons: [{ transportUrl: "https://addon.example.org/TOKEN/manifest.json", flags: {}, manifest: { id: "org.example.one", name: "Example One" } }] },
    library: [{
      _id: "0001",
      d: { _id: "tt0000999", _ctime: "2026-01-01T10:00:00.000Z", _mtime: "2026-01-02T10:00:00.000Z", type: "movie", name: "Harbour Lights", removed: false, temp: false, state: { video_id: "tt0000999", timeOffset: 1_200_000, duration: 5_400_000, lastWatched: "2026-01-02T10:00:00.000Z" } },
    }],
  };
  const settings = await openSettings(app, "Advanced");
  await settings.getByLabel("Stremio export file").setInputFiles({ name: "export.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(file)) });
  await expect(settings.getByText("1 title Polarity can show")).toBeVisible();
  await expect(settings.getByRole("switch", { name: /^Where you left off/ })).toBeChecked();
  const addon = settings.getByRole("switch", { name: /^Example One/ });
  await expect(addon).not.toBeChecked();
  await settings.getByRole("button", { name: "Import", exact: true }).click();
  await expect(settings.getByText("Added 1 title to your library and 1 progress entry.")).toBeVisible();
  await expect(addon).toHaveCount(0);
});

/** Minimal deflated ZIP (CRCs 0; Letterboxd import doesn't check them). */
function zipOf(files: Record<string, string>): Buffer {
  const locals: Buffer[] = [], centrals: Buffer[] = [];
  let offset = 0;
  for (const [path, text] of Object.entries(files)) {
    const [name, raw] = [Buffer.from(path), Buffer.from(text)];
    const body = deflateRawSync(raw), local = Buffer.alloc(30), central = Buffer.alloc(46);
    local.writeUInt32LE(0x04034b50, 0); local.writeUInt16LE(8, 8);
    local.writeUInt32LE(body.length, 18); local.writeUInt32LE(raw.length, 22); local.writeUInt16LE(name.length, 26);
    central.writeUInt32LE(0x02014b50, 0); central.writeUInt16LE(8, 10);
    central.writeUInt32LE(body.length, 20); central.writeUInt32LE(raw.length, 24); central.writeUInt16LE(name.length, 28); central.writeUInt32LE(offset, 42);
    locals.push(local, name, body); centrals.push(central, name);
    offset += 30 + name.length + body.length;
  }
  const dir = Buffer.concat(centrals), end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(centrals.length / 2, 8); end.writeUInt16LE(centrals.length / 2, 10);
  end.writeUInt32LE(dir.length, 12); end.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, dir, end]);
}

test("a Letterboxd export ZIP is read on the device, its films found by title and year, the rest left to pick (#87)", async ({ app }) => {
  const zip = zipOf({
    "letterboxd-someone/watched.csv": "Date,Name,Year,Letterboxd URI\n2026-01-02,The Glass Orchard,2024,https://boxd.example.com/a\n2026-01-03,A Film Nobody Lists,1990,https://boxd.example.com/b\n",
    "letterboxd-someone/watchlist.csv": "Date,Name,Year,Letterboxd URI\n2026-01-01,Northbound,2023,https://boxd.example.com/c\n",
    "letterboxd-someone/ratings.csv": "Date,Name,Year,Letterboxd URI,Rating\n2026-01-02,The Glass Orchard,2024,https://boxd.example.com/a,4\n",
  });
  const settings = await openSettings(app, "Advanced");
  await settings.locator('input[type="file"][accept*="zip"]').setInputFiles({ name: "letterboxd-someone.zip", mimeType: "application/zip", buffer: zip });
  await expect(settings.getByText("3 films", { exact: true })).toBeVisible();
  await expect(settings.getByText(/Ratings aren't imported/)).toBeVisible();
  await settings.getByRole("button", { name: "Import", exact: true }).click();
  await expect(settings.getByText(/^Found 2 films: added 1 film to your library and marked 1 film watched\. 1 film to pick below\./)).toBeVisible();
  const pick = settings.locator(".settings-pick");
  await expect(pick.getByText("A Film Nobody Lists (1990)")).toBeVisible();
  await pick.getByRole("button", { name: "Skip" }).click();
  await expect(pick).toHaveCount(0);
});

test("Download Season downloads every released episode of the season, then says so (#24)", async ({ app }) => {
  await openTitle(app, "Series", "Fieldwork");
  const options = app.locator(".seasons-bar").getByRole("button", { name: "Season Options" });
  await options.click();
  const season = app.getByRole("menuitem", { name: /^Download Season/ });
  await expect(season).toBeEnabled();
  await expect(app.locator(".detail-actions").getByRole("button", { name: /^Download/ })).toHaveCount(0);
  await season.click();
  await options.click();
  await expect(app.getByRole("menuitem", { name: "Season Downloaded" })).toBeDisabled({ timeout: 15_000 });
  await app.keyboard.press("Escape");
  const released = app.locator(".episode-card:has(.episode-card-main:not([disabled]))");
  const count = await released.count();
  expect(count).toBeGreaterThan(1);
  await expect(released.getByRole("button", { name: "Delete Downloaded Episode" })).toHaveCount(count);
});

test("an anime season tab downloads its released episodes; a film's tab shows the film as a card to play (#352)", async ({ app }) => {
  await serveAnimeMock(app, franchiseMedia, franchiseZip);
  await expect(app.locator(".row").first()).toBeVisible();
  await openAnime(app, FRANCHISE.show.anilist);
  const seasons = app.locator(`.anime-detail[data-anime="${FRANCHISE.show.anilist}"]`).last().locator(".seasons");
  await expect(seasons.locator(".seasons-tabs")).toBeVisible({ timeout: 15_000 });
  await expect(seasons.locator(".episode-card")).toHaveCount(FRANCHISE.show.episodes, { timeout: 15_000 });
  const season = seasons.getByRole("button", { name: /^Download Season/ });
  await expect(season).toBeEnabled();
  await season.click();
  await expect(seasons.getByRole("button", { name: "Season Downloaded" })).toBeDisabled({ timeout: 15_000 });
  await expect(seasons.getByRole("button", { name: "Delete Downloaded Episode" })).toHaveCount(FRANCHISE.show.episodes);

  await seasons.locator(".seasons-tabs").getByRole("radio", { name: /The Last Ford$/ }).click();
  const film = seasons.locator(`.film-card[data-film="${FRANCHISE.film.anilist}"]`);
  await expect(film).toBeVisible({ timeout: 15_000 });
  await expect(seasons.locator(".episode-card")).toHaveCount(0);
  await expect(seasons.getByRole("button", { name: /^Download Season/ })).toHaveCount(0);
  await expect(film.locator(".film-card-title")).toHaveText(FRANCHISE.film.name);
  for (const fact of ["2003", "1h 44m"]) await expect(film.locator(".film-card-facts")).toContainText(fact);
  await expect(film.locator(".film-card-overview")).toContainText("last crossing");
  await expect(film.getByRole("button", { name: "Sources" })).toBeEnabled();
  await expect(film.getByRole("button", { name: "Download Movie", exact: true })).toBeVisible();
  await film.getByRole("button", { name: `Play ${FRANCHISE.film.name}` }).click();
  await expect(app.locator(".player")).toBeVisible({ timeout: 15_000 });
});

test("the season toolbar stays where it is whichever tab is chosen, and nothing in it is cut off at the least window width (#426)", async ({ app }) => {
  await serveAnimeMock(app, sagaMedia, sagaZip);
  await expect(app.locator(".row").first()).toBeVisible();
  await openAnime(app, SAGA.first.anilist);
  const seasons = app.locator(`.anime-detail[data-anime="${SAGA.first.anilist}"]`).last().locator(".seasons");
  const tools = seasons.locator(".anime-episodes-tools");
  const download = seasons.getByRole("button", { name: /^Download Season/ });
  const layout = seasons.getByRole("radiogroup", { name: "Episode layout" });
  const place = async () => {
    const handles = await Promise.all([seasons.locator(".seasons-tabs").elementHandle(), download.elementHandle(), layout.elementHandle()]);
    try {
      return await app.evaluate(([t, d, l]) => {
        const [tr, dr, lr] = [t!.getBoundingClientRect(), d!.getBoundingClientRect(), l!.getBoundingClientRect()];
        return { download: [dr.x - tr.x, dr.y - tr.y, dr.height], layout: [lr.x - tr.x, lr.y - tr.y, lr.height] };
      }, handles);
    } finally {
      await Promise.all(handles.map((h) => h?.dispose()));
    }
  };
  await expect(seasons.locator(".episode-card")).toHaveCount(SAGA.first.episodes, { timeout: 15_000 });
  await expect(download).toBeVisible();
  await expect(app.locator(".page[data-motion]")).toHaveCount(0);
  const first = await place();
  await seasons.locator(".seasons-tabs").getByRole("radio", { name: "The Long Road" }).click();
  await expect(tools.locator(".expanding-search")).toBeVisible({ timeout: 15_000 });
  await expect(tools.getByText("Skip Filler")).toBeVisible();
  await expect(download).toBeVisible();
  expect((await place()).download[1]).toBe(first.download[1]);
  expect((await place()).layout[1]).toBe(first.layout[1]);
  await seasons.locator(".seasons-tabs").getByRole("radio", { name: "Season 1" }).click();
  await expect(tools.locator(".expanding-search")).toHaveCount(0, { timeout: 15_000 });
  expect(await place()).toEqual(first);

  await app.setViewportSize({ width: 943, height: 800 });
  await seasons.locator(".seasons-tabs").getByRole("radio", { name: "The Long Road" }).click();
  const ranges = seasons.getByRole("combobox", { name: "Episodes" });
  await expect(ranges).toBeVisible({ timeout: 15_000 });
  await ranges.click();
  await app.getByRole("option", { name: "Episodes 1101–1200" }).click();
  await expect(ranges).toContainText("Episodes 1101–1200");
  for (const control of [ranges, tools.locator(".expanding-search-icon"), tools.locator(".anime-filler-chip"), download, layout]) {
    const cut = await control.evaluate((el) => {
      const r = el.getBoundingClientRect();
      if (r.left < 0 || r.right > innerWidth || r.width === 0) return `outside the window: ${r.left}–${r.right}`;
      for (let p = el.parentElement; p; p = p.parentElement) {
        if (getComputedStyle(p).overflowX === "visible") continue;
        const b = p.getBoundingClientRect();
        if (r.left < b.left - 0.5 || r.right > b.right + 0.5) return `cut by .${p.className}: ${r.left}–${r.right} in ${b.left}–${b.right}`;
      }
      return null;
    });
    expect(cut, await control.evaluate((el) => el.className || el.tagName)).toBeNull();
  }
});

test("a long anime lists the episodes its series' catalog skips, between their neighbours, and plays them by the entry's Kitsu id (#427)", async ({ app }) => {
  await serveAnimeMock(app, (id) => (id === GAP_ANIME.anilist ? longAnimeMedia(GAP_ANIME) : undefined), (id) => (id === GAP_ANIME.anilist ? longAnimeZip(GAP_ANIME) : undefined));
  await expect(app.locator(".row").first()).toBeVisible();
  await openAnime(app, GAP_ANIME.anilist);
  const page = app.locator(`.anime-detail[data-anime="${GAP_ANIME.anilist}"]`).last();
  await page.getByRole("button", { name: "Find an episode by number or title" }).click();
  const find = page.getByRole("textbox", { name: "Find an episode by number or title" });
  for (const [n, id] of [[99, `${GAP_ANIME.imdb}:2:49`], [100, `kitsu:${GAP_ANIME.kitsu}:100`], [101, `kitsu:${GAP_ANIME.kitsu}:101`], [102, `${GAP_ANIME.imdb}:3:2`]] as const) {
    await find.fill(String(n));
    const epCard = page.locator(".seasons .episode-card");
    await expect(epCard).toHaveCount(1, { timeout: 15_000 });
    await expect(epCard).toHaveAttribute("data-video", id);
    await expect(epCard).toContainText(`The Lantern's Road, Part ${n}`);
  }
  await find.fill("");
  await expect(page.getByRole("radio", { name: /^\d+–\d+$/ })).toHaveText(["1–100", "101–150"]);
  await find.fill("101");
  await page.locator(".seasons .episode-card .episode-card-main").click();
  await expect(app.locator(".player")).toBeVisible({ timeout: 15_000 });
});

test("a movie's page has a Download button, behind More, that names what it downloads; a show's action row has none (#26)", async ({ app }) => {
  await openTitle(app, "Series", "Fieldwork");
  const actions = app.locator(".detail-actions");
  await expect(actions.locator(".detail-play")).toBeVisible();
  await expect(actions.getByRole("button", { name: /^Download/ })).toHaveCount(0);
  await openTitle(app, "Movies", "The Glass Orchard");
  await actions.getByRole("button", { name: "More actions" }).click();
  await expect(actions.getByRole("button", { name: "Download Movie", exact: true })).toBeVisible();
});

test("on a new install Discord shows only that something plays, never the title (#150)", async ({ app }) => {
  await playGlassOrchard(app);
  await expect.poll(async () => (await discordSent(app)).at(-1)).toMatchObject({ details: "Watching on Polarity" });
  expect(JSON.stringify(await discordSent(app))).not.toContain("Glass Orchard");
  expect((await discordSent(app)).at(-1)?.image).toBeUndefined();
  await app.keyboard.press("Escape");
  await expect.poll(async () => (await discordSent(app)).at(-1)).toBeNull();
});

test("with Show on Discord set to the title, the player sends what plays, its pause, and clears it on close (#31)", async ({ app }) => {
  const settings = await openSettings(app, "Player");
  await settings.getByRole("combobox", { name: "Show on Discord" }).click();
  await app.getByRole("option", { name: "What you're watching" }).click();
  await settings.getByRole("button", { name: "Close settings" }).click();
  await playGlassOrchard(app);
  await expect.poll(async () => (await discordSent(app)).at(-1)).toMatchObject({ details: "The Glass Orchard" });
  expect((await discordSent(app)).at(-1)?.end).toBeGreaterThan(Date.now());
  await app.keyboard.press(" ");
  await expect.poll(async () => (await discordSent(app)).at(-1)?.state).toBe("Paused");
  await closeWith(app, "Escape", app.locator(".player"));
  await expect.poll(async () => (await discordSent(app)).at(-1)).toBeNull();
  expect((await discordSent(app))[0]).not.toBeNull();
});

test("a Home shelf's heading opens its browse page with the filter on, and Back returns to the same place (#48)", async ({ app }) => {
  const home = app.locator('.page[data-active="true"] .scroll');
  const heading = app.getByRole("button", { name: "New Movies", exact: true });
  await heading.scrollIntoViewIfNeeded();
  const before = await home.evaluate((el) => el.scrollTop);
  expect(before).toBeGreaterThan(0);
  await heading.focus();
  await app.keyboard.press("Enter");
  await expect(app.getByRole("heading", { level: 1, name: "Movies" })).toBeVisible();
  await expect(app.getByRole("radiogroup", { name: "Catalog" }).getByRole("radio", { name: "New" })).toBeChecked();
  await expect(app.getByRole("group", { name: "Filter by genre" }).getByRole("button", { name: "All", exact: true })).toHaveAttribute("aria-pressed", "true");
  await app.keyboard.press("Escape");
  await expect(heading).toBeVisible();
  expect(await home.evaluate((el) => el.scrollTop)).toBe(before);

  const known = ["Action & Adventure", "Sci-Fi Movies", "Animated Movies", "Comedy Movies", "Horror Movies", "Thrillers", "Romance Movies", "Crime Movies", "Fantasy Movies", "Documentaries", "Comedy Series", "Crime Series", "Drama Series", "Sci-Fi & Fantasy Series", "Animated Series", "Mystery Series", "Docuseries"];
  const pick = (await app.locator(".row-title-link").allTextContents()).map((t) => t.trim()).find((t) => known.includes(t));
  expect(pick).toBeDefined();
  await app.getByRole("button", { name: pick, exact: true }).click();
  await expect(app.getByRole("radiogroup", { name: "Catalog" }).getByRole("radio", { name: "Popular" })).toBeChecked();
  await expect(app.getByRole("group", { name: "Filter by genre" }).getByRole("button", { name: "All", exact: true })).toHaveAttribute("aria-pressed", "false");
});

test("an add-on's catalogs: off at first, switched on and ordered in Settings, rows on Home, browsed in Discover, searched (#206)", async ({ app }) => {
  const rowTitles = () => app.locator(".home-rows .row-title").allTextContents();
  await expect(app.getByText("Continue Watching")).toBeVisible();
  expect((await rowTitles()).filter((t) => t.includes("Example Lists"))).toEqual([]);
  const settings = await openSettings(app, "Add-ons");
  await settings.getByRole("button", { name: /^Open Films/ }).click();
  await expect(settings.getByRole("switch", { name: /lists? on Home/ })).toHaveCount(0);
  await settings.getByRole("button", { name: /^Example Lists/ }).click();
  await settings.getByRole("switch", { name: "Show its 3 lists on Home" }).check();
  const order = settings.getByRole("list", { name: "Order on Home" });
  await expect(order.getByRole("listitem")).toHaveText([/Staff Picks/, /Weekend Series/, /Late Night/]);
  await settings.getByRole("button", { name: "Move Weekend Series up" }).click();
  await expect(order.getByRole("listitem")).toHaveText([/Weekend Series/, /Staff Picks/, /Late Night/]);
  await expect(settings.getByRole("button", { name: "Move Weekend Series up" })).toBeDisabled();
  await app.keyboard.press("Escape");

  const picks = app.getByRole("button", { name: "Staff Picks · Example Lists", exact: true });
  await expect(picks).toBeVisible();
  await app.locator('[data-addon-row="late"]').scrollIntoViewIfNeeded();
  await expect(app.locator('[data-addon-row="late"] .row')).toHaveCount(0);
  const titles = (await rowTitles()).map((t) => t.trim());
  expect(titles.slice(0, 3)).toEqual(["Continue Watching", "Weekend Series · Example Lists", "Staff Picks · Example Lists"]);
  expect(titles).not.toContain("Late Night · Example Lists");
  await expect(app.locator('[data-addon-row="picks"] .card')).toHaveCount(4);

  await picks.click();
  await expect(app.getByRole("heading", { level: 1, name: "Movies" })).toBeVisible();
  await expect(app.getByRole("combobox", { name: "List" })).toHaveText(/Staff Picks · Example Lists/);
  await expect(app.getByRole("radiogroup", { name: "Catalog" })).toHaveCount(0);
  await expect(app.getByRole("group", { name: "Filter by genre" }).getByRole("button")).toHaveText(["All", "Drama", "Comedy"]);
  await expect(app.locator(".scroll .card").nth(4)).toBeAttached();

  await app.getByRole("textbox", { name: "Search" }).fill("orchard");
  const found = app.locator(".search-rows .row").filter({ has: app.getByRole("heading", { name: "Search · Example Lists" }) });
  await expect(found.locator(".card").first()).toBeVisible();
  await expect(app.locator(".search-rows .row-title").last()).toHaveText("Search · Example Lists");
});

test("with seasons as separate shows, Continue Watching names the anime entry the episode is part of, and only then (#22)", async ({ app }) => {
  const row = app.locator(".row").filter({ has: app.getByRole("heading", { name: "Continue Watching" }) });
  expect((await row.locator(".card").first().textContent()) ?? "").toContain("S2");
  await initStorage(app, {
    "polar.prefs": { animeSeparateEntries: true },
    "polar.animeEntries.v1": { tt9200001: { "21": { title: { english: "Paper Moon Part 2" }, runs: [[2, 1, 12, 1]], at: 1 } } },
  });
  const first = row.locator(".card").first();
  await expect(first).toContainText("Paper Moon Part 2");
  await expect(first).toContainText("Episode 3 · Chapter 3: Crossings");
  await initStorage(app, { "polar.prefs": { animeSeparateEntries: false } });
  await expect(first).not.toContainText("Paper Moon Part 2");
  await expect(first).toContainText("S2");
});

test("on the desktop, Episodes is a list above its button: the one playing opens on its still, the season heading opens the seasons, and a pick plays it", async ({ app }) => {
  await openTitle(app, "Series", "Fieldwork");
  await expect(app.locator(".episode-card")).toHaveCount(10);
  await app.locator(".episode-card-main:not([disabled])").nth(5).click();
  const player = await expectPlayer(app);
  const episodes = player.locator(".player-dock").getByRole("button", { name: "Episodes", exact: true });
  await expect(async () => { await wakeControls(app); await episodes.click({ timeout: 2_000 }); }).toPass();
  const menu = app.locator(".ep-menu");
  await expect(menu.locator(".ep-menu-title")).toHaveText("Season 1");
  const playing = menu.locator('.ep-menu-item[aria-current="true"]');
  await expect(playing.locator(".ep-menu-still")).toBeVisible();
  await expect(playing.locator(".ep-menu-row")).toBeFocused();
  const [list, row] = await Promise.all([boxOf(app.locator(".options-overlay[data-open=true] .options-list")), boxOf(playing)]);
  expect(row.y).toBeGreaterThanOrEqual(list.y);
  expect(row.y + row.height).toBeLessThanOrEqual(list.y + list.height);
  await menu.getByRole("button", { name: "Seasons" }).click();
  await menu.getByRole("radio", { name: "Season 2" }).click();
  await expect(menu.locator(".ep-menu-title")).toHaveText("Season 2");
  await expect(player).toHaveAttribute("data-started", "true");
  const first = menu.locator(".ep-menu-row:not([disabled])").first();
  const name = (await first.getAttribute("aria-label"))!.replace(/^\d+\. /, "");
  await first.click();
  await expect(app.locator(".options-overlay")).toHaveCount(0);
  await expect(player.locator(".player-title")).toContainText(name);
});

test("a source's i button shows what the source carries with every key masked, on the title page and in the player (#229)", async ({ app }) => {
  const readCopied = await captureClipboard(app);
  await openChooseSource(app);
  const rows = app.locator(".sheet .stream-row-wrap"), last = rows.last();
  await expect(rows.first().locator(".stream-info")).toHaveCSS("opacity", "0");
  await last.hover();
  await expect(last.locator(".stream-info")).toHaveCSS("opacity", "1");
  await expect(rows.first().locator(".stream-info")).toHaveCSS("opacity", "0");
  await last.getByRole("button", { name: "Source info" }).click();

  const panel = app.getByRole("dialog", { name: "Source Info" });
  for (const text of ["Open Mirror", "IMDb tt0000001 (tt0000001)", "https://media.example/token/•••/4.mp4?apikey=•••", "Request header Authorization", "Direct link"])
    await expect(panel).toContainText(text);
  const table = panel.getByRole("table");
  await expect(table.getByRole("columnheader")).toHaveText(["Factor", "This source", "Points"]);
  await expect(table.getByRole("rowheader", { name: "Resolution", exact: true })).toBeVisible();
  await expect(table.getByRole("rowheader", { name: "Total" })).toBeVisible();
  await expect(panel).toContainText(/Rank\s*\d+(st|nd|rd|th) of \d+/);
  expect(await panel.textContent()).not.toContain("TOKEN0000");
  await panel.getByRole("button", { name: "Copy" }).click();
  await expect(panel.getByRole("button", { name: "Copied" })).toBeVisible();
  const copied = await readCopied();
  expect(copied).toContain("Request header Authorization: •••");
  expect(copied).toMatch(/Best Match\n  Factor +This source +Points\n/);
  expect(copied).toContain("Mirror https://mirror.example.org/•••/film.mkv apikey=•••");
  expect(copied).not.toContain("TOKEN0000");
  await closeWith(app, "Escape", panel);
  await expect(app.locator(".sheet")).toBeVisible();
  await expect(last.locator(".stream-row")).toBeFocused();
  await closeWith(app, "Escape", app.locator(".sheet"));

  await app.getByRole("button", { name: "Play", exact: true }).click();
  await expectPlayer(app);
  await openPlayerControl(app, "Sources");
  const list = app.getByRole("radiogroup", { name: "Sources" }), row = list.locator(".options-item-wrap").last();
  await expect(list.locator(".options-item-wrap").first().locator(".options-info")).toHaveCSS("opacity", "0");
  await row.hover();
  await row.getByRole("button", { name: "Source info" }).click();
  await expect(panel).toContainText("https://media.example/token/•••/4.mp4?apikey=•••");
  expect(await panel.textContent()).not.toContain("TOKEN0000");
  await closeWith(app, "Escape", panel);
  await expect(list).toBeVisible();
});

test.describe("signed in, on a fresh profile", () => {
  test.use({ account: true });
  const videoTime = (app: Page) => app.locator(".player video").evaluate((v: HTMLVideoElement) => v.currentTime);

  async function showOnDiscord(page: Page, mode: string) {
    const settings = await openSettings(page, "Player");
    await settings.getByRole("combobox", { name: "Show on Discord" }).click();
    await page.getByRole("option", { name: mode }).click();
    await expect(settings.getByRole("combobox", { name: "Who can join from Discord" })).toHaveText(/Ask me/);
    await settings.getByRole("button", { name: "Close settings" }).click();
  }

  async function startPartyInPlayer(app: Page) {
    await openPlayerControl(app, "Watch Party");
    await expect(partySurfaces(app)).toHaveCount(1);
    await app.getByRole("button", { name: "Start a Watch Party" }).click();
    await expect(app.getByRole("button", { name: "End Party" })).toBeVisible();
  }

  async function openAndEnableFriends(app: Page) {
    await openProfileMenu(app, /^Friends/);
    const panel = app.getByRole("dialog", { name: "Friends" });
    await expect(panel.getByRole("button", { name: "Turn On Friends" })).toBeVisible();
    await panel.getByRole("button", { name: "Turn On Friends" }).click();
    return panel;
  }

  const backToParty = async (app: Page) => {
    await expect(app.locator(".player")).toHaveCount(0);
    await app.locator(".party-badge").click();
    await app.locator(".party-popover").getByRole("button", { name: "Go to the Current Stream" }).click();
    await expectPlayer(app);
  };

  test("someone pressing Join on Discord asks, the host allows, and they're in the party (#153, #154, #357)", async ({ app }) => {
    await showOnDiscord(app, "That you're watching");
    await playGlassOrchard(app);
    await expect.poll(async () => (await discordSent(app)).at(-1)?.details).toBe("Watching on Polarity");
    expect((await discordSent(app)).at(-1)?.buttons).toBeUndefined();
    expect((await discordSent(app)).at(-1)?.join).toBeUndefined();
    await startPartyInPlayer(app);
    await app.keyboard.press("Escape");

    await expect.poll(async () => (await discordSent(app)).at(-1)?.join?.secret).toMatch(/^[A-Za-z0-9_-]{43}$/);
    const join = (await discordSent(app)).at(-1)!.join!;
    expect((await discordSent(app)).at(-1)?.buttons).toBeUndefined();
    expect(join.ask).toBe(true);
    expect(join.size).toEqual([1, 10]);
    for (const c of (await app.evaluate(() => document.body.innerText)).match(/\b[A-Z0-9]{6}\b/g) ?? []) {
      expect(join.secret).not.toContain(c);
      expect(join.party).not.toContain(c);
    }

    const joiner = await app.context().newPage();
    await joiner.route((u) => u.protocol.startsWith("http") && u.host !== new URL(app.url()).host && u.host !== "media.example", (r) => r.abort("blockedbyclient"));
    await serveMedia(joiner);
    await joiner.goto("/fake.html?account=1");
    await expect(joiner.locator("#root > *").first()).toBeAttached();
    await deepLink(joiner, `polarity://party/${join.secret}`);
    const question = joiner.getByRole("dialog", { name: "Join a watch party?" });
    await expect(question).toContainText("Robin");
    await expect(app.getByRole("dialog", { name: /wants to join/ })).toHaveCount(0);
    await question.getByRole("button", { name: "Ask to Join" }).click();
    await expect(joiner.getByTestId("party-discord-status")).toHaveText("Waiting for the host to let you in…");

    const request = app.getByRole("dialog", { name: "Robin wants to join" });
    await expect(request).toBeVisible();
    await request.getByRole("button", { name: "Allow" }).click();
    await expect(request).toHaveCount(0);
    await expect(joiner.locator(".player")).toBeVisible();
    await expect(joiner.getByTestId("party-discord-status")).toHaveCount(0);
    await expect(app.getByRole("dialog", { name: /wants to join/ })).toHaveCount(0);
    await joiner.close();
  });

  test("Watch in Polarity carries the title; a polarity://title link opens its page (#153)", async ({ app }) => {
    await showOnDiscord(app, "What you're watching");
    await playGlassOrchard(app);
    await expect.poll(async () => (await discordSent(app)).at(-1)?.buttons?.[0]?.label).toBe("Watch in Polarity");
    const url = new URL((await discordSent(app)).at(-1)!.buttons![0].url);
    expect(url.origin + url.pathname).toBe("https://getpolar.app/watch/");
    expect(url.searchParams.get("type")).toBe("movie");
    expect(url.searchParams.get("id")).toMatch(/^tt\d+$/);
    await closeWith(app, "Escape", app.locator(".player"));
    await nav(app, "Home");
    await deepLink(app, `polarity://title/movie/${url.searchParams.get("id")!}`);
    await expect(titleVisible(app, "The Glass Orchard")).toBeVisible();
    await deepLink(app, "polarity://play/movie/tt0000000");
  });

  test("the browser extension's links: a TMDB title opens its page, a video asks before a party starts on it (#208)", async ({ app }) => {
    await serveMedia(app);
    await deepLink(app, "polarity://title/movie/tmdb:1");
    await expect(titleVisible(app, "Northbound")).toBeVisible();
    await deepLink(app, "polarity://title/movie/tmdb:999999");
    const problem = app.getByRole("alertdialog", { name: "Couldn't open that title" });
    await expect(problem).toContainText("TMDB key");
    await problem.getByRole("button", { name: "OK" }).click();
    await expect(problem).toHaveCount(0);
    await deepLink(app, "polarity://together?u=https%3A%2F%2Fmedia.example%2Ffilm.mp4&t=12&n=An%20open%20film");
    const question = app.getByRole("dialog", { name: "Watch together?" });
    await expect(question.getByTestId("party-link-url")).toHaveText("https://media.example/film.mp4");
    await expect(question).toContainText("An open film");
    await expect(question).toContainText("It starts at 0:12");
    await expect(app.locator(".player")).toHaveCount(0);
    await question.getByRole("button", { name: "Watch Together" }).click();
    await expect(question).toHaveCount(0);
    await expect(app.locator(".player")).toBeVisible();
    await expect(partySurfaces(app)).toHaveCount(0);
  });

  test("starting a watch party in the player leaves one party panel up, with the focus in it (#247)", async ({ app }) => {
    await playGlassOrchard(app);
    await startPartyInPlayer(app);
    await expect(partySurfaces(app)).toHaveCount(1);
    await expect(app.getByRole("button", { name: "Copy Invite" })).toBeFocused();
  });

  test("Friends: off until turned on; then a code, requests, friends with what they're doing, and joining a friend's party (#135)", async ({ app }) => {
    const panel = await openAndEnableFriends(app);
    await expect(panel.getByLabel(/^Friend code \w /)).toHaveText("FAKE-2345");
    const alex = panel.getByRole("region", { name: "Requests" }).getByRole("listitem").filter({ hasText: "Alex" });
    await expect(alex).toContainText("Wants to be friends");
    const sam = panel.getByRole("region", { name: "Friends" }).getByRole("listitem").filter({ hasText: "Sam" });
    await expect(sam).toContainText("In a watch party · Big Buck Bunny");
    await alex.getByRole("button", { name: "Accept" }).click();
    await expect(panel.getByRole("region", { name: "Requests" })).toHaveCount(0);
    await expect(panel.getByRole("region", { name: "Friends" }).getByRole("listitem").filter({ hasText: "Alex" })).toContainText("Online");
    await panel.getByRole("textbox", { name: "Friend code" }).fill("fake-2345");
    await panel.getByRole("button", { name: "Add", exact: true }).click();
    await expect(panel.getByText("That's your own friend code.")).toBeVisible();
    await panel.getByRole("textbox", { name: "Friend code" }).fill("wxyz-6789");
    await panel.getByRole("button", { name: "Add", exact: true }).click();
    await expect(panel.getByRole("region", { name: "Sent" }).getByRole("listitem")).toContainText("Kai");
    await sam.getByRole("button", { name: "Join" }).click();
    await expect(panel.getByText("Joining the watch party…")).toBeVisible();
    await expect(partySurfaces(app)).toHaveCount(1);
  });

  test("a friend's invite shows as a toast; Join opens the Friends panel while joining (#135)", async ({ app }) => {
    await openAndEnableFriends(app);
    await expect(app.getByLabel(/^Friend code \w /)).toBeVisible();
    await closeWith(app, "Escape", partySurfaces(app));
    await app.evaluate(() => (globalThis as { __polarFakeFriendInvite?: () => void }).__polarFakeFriendInvite?.());
    const toast = app.locator('[data-kind="friend-invite"]');
    await expect(toast).toContainText(/^Sam invited you to/);
    await toast.getByRole("button", { name: "Join" }).click();
    await expect(app.getByRole("dialog", { name: "Friends" }).getByText("Joining the watch party…")).toBeVisible();
    await expect(toast).toHaveCount(0);
  });

  test("Settings → Account → Share add-ons and keys: three choices, between this account's profiles by default (#429)", async ({ app }) => {
    await openProfileMenu(app, "Account");
    const row = app.locator('[data-setting="shareSetup"]'), pick = row.getByRole("combobox");
    await expect(row).toContainText("Share add-ons and keys");
    await expect(pick).toContainText("Between this account's profiles");
    await pick.click();
    await expect(app.getByRole("option")).toHaveText(["Not shared", "Between this account's profiles", "With every account on this device"]);
    await app.getByRole("option", { name: "Not shared" }).click();
    await expect(pick).toContainText("Not shared");
    expect((await readPrefs(app)).shareSetup).toBe("none");
  });

  test("Settings → Account → Friends: on and off for this profile, and what friends see (#135)", async ({ app }) => {
    await openProfileMenu(app, "Account");
    const row = app.locator('[data-setting="friendsEnabled"]');
    await expect(row).toBeVisible();
    await expect(app.locator('[data-setting="friendsOnline"]')).toHaveCount(0);
    await row.getByRole("switch").click();
    await expect(app.locator('[data-setting="friendsOnline"]')).toBeVisible();
    await app.locator('[data-setting="friendsOnline"]').getByRole("combobox").click();
    await app.getByRole("option", { name: "Nobody" }).click();
    const joinSwitch = app.locator('[data-setting="friendsJoin"]').getByRole("switch");
    await expect(joinSwitch).toBeDisabled();
    expect(await joinSwitch.isChecked()).toBe(false);
  });

  test("a profile that never chose has Friends on: seen online, joinable, what's on hidden (#428)", async ({ app }) => {
    await app.goto("/fake.html?account=1&friends=new");
    await openProfileMenu(app, "Account");
    await expect(app.locator('[data-setting="friendsEnabled"]').getByRole("switch")).toBeChecked();
    await expect(app.locator('[data-setting="friendsOnline"]').getByRole("combobox")).toContainText("Friends");
    await expect(app.locator('[data-setting="friendsWatching"]').getByRole("combobox")).toContainText("Nobody");
    await expect(app.locator('[data-setting="friendsJoin"]').getByRole("switch")).toBeChecked();
  });

  test("a link watched from the Join a Watch Party dialog closes the dialog before the player's panel opens (#247)", async ({ app }) => {
    await openProfileMenu(app, "Join Watch Party");
    await expect(partySurfaces(app)).toHaveCount(1);
    await app.getByRole("textbox", { name: "Video link" }).fill("https://media.example/film.mp4");
    await app.getByRole("button", { name: "Watch", exact: true }).click();
    await expect(app.locator(".player")).toBeVisible();
    await expect(partySurfaces(app)).toHaveCount(0);
    await app.locator(".player").hover();
    await app.getByRole("button", { name: /^Watch Party \(1\)$/ }).click();
    await expect(app.getByRole("button", { name: "End Party" })).toBeVisible();
    await expect(partySurfaces(app)).toHaveCount(1);
  });

  test("out of the player in a party on an episode, Go to the Current Stream opens it where the party is (#387)", async ({ app }) => {
    await openTitle(app, "Series", "Fieldwork");
    await app.locator(".episode-card-main:not([disabled])").first().click();
    const player = await expectPlayer(app);
    await startPartyInPlayer(app);
    await closeWith(app, "Escape", partySurfaces(app));
    await closeWith(app, "Escape", player);
    await nav(app, "Movies");
    await app.waitForTimeout(3000);
    await backToParty(app);
    await expect(app.locator(".player-title")).toContainText("Fieldwork");
    await expect.poll(() => videoTime(app)).toBeGreaterThan(2.5);
    await expect(app.getByRole("button", { name: "Pause" })).toBeVisible();
    await app.keyboard.press(" ");
    await expect(app.getByRole("button", { name: "Play", exact: true })).toBeVisible();
    const pausedAt = await videoTime(app);
    await app.keyboard.press("Escape");
    await app.waitForTimeout(2000);
    await backToParty(app);
    await expect(app.getByRole("button", { name: "Play", exact: true })).toBeVisible();
    await expect.poll(() => videoTime(app)).toBeCloseTo(pausedAt, 0);
  });

  test("out of the player in a party on a link, Go to the Current Stream plays the link again (#387)", async ({ app }) => {
    await watchPartyLink(app, "https://media.example/film.mp4");
    await closeWith(app, "Escape", await expectPlayer(app));
    await app.waitForTimeout(3000);
    await backToParty(app);
    await expect(app.locator(".player video")).toHaveAttribute("src", "https://media.example/film.mp4");
    await expect.poll(() => videoTime(app)).toBeGreaterThan(2.5);
  });

  test("a YouTube link plays in YouTube's embedded player with its own controls, nothing of ours over it (#201, #384)", async ({ app }) => {
    const { commands } = await serveYouTube(app);
    await watchPartyLink(app, "https://youtu.be/abc-DEF_123?si=xxx");
    const player = app.locator(".player"), frame = app.locator("iframe.player-youtube"), bar = app.locator(".player-yt-bar");
    await expect(frame).toHaveAttribute("src", /^https:\/\/www\.youtube-nocookie\.com\/embed\/abc-DEF_123\?.*enablejsapi=1/);
    await expect(frame).not.toHaveAttribute("src", /controls=0/);
    await expect(app.locator(".player video")).toHaveCount(0);
    await expect(player).toHaveAttribute("data-started", "true");
    await expect(player).toHaveAttribute("data-engine", "youtube");
    await expect(app.locator(".player-status")).toHaveCount(0);
    await expect(app.locator(".player-top, .player-center, .player-bottom, .player-surface, .player-heading")).toHaveCount(0);
    await expect(player).not.toContainText("An Open Film");
    const overlaps = () =>
      app.evaluate(() => {
        const player = document.querySelector(".player")!, frame = document.querySelector("iframe.player-youtube")!, f = frame.getBoundingClientRect();
        const drawn = (el: Element) => {
          let { left, top, right, bottom } = el.getBoundingClientRect();
          for (let a: Element | null = el; a && a !== player; a = a.parentElement) {
            const s = getComputedStyle(a);
            if (s.opacity === "0") return null;
            if (a !== el && (s.overflowX !== "visible" || s.overflowY !== "visible")) {
              const c = a.getBoundingClientRect();
              left = Math.max(left, c.left); top = Math.max(top, c.top); right = Math.min(right, c.right); bottom = Math.min(bottom, c.bottom);
            }
          }
          return { left, top, right, bottom };
        };
        return [...document.querySelectorAll(".player *")]
          .filter((el) => !el.contains(frame) && getComputedStyle(el).visibility !== "hidden")
          .map((el) => [el, drawn(el)] as const)
          .filter(([, r]) => r && r.right - r.left > 0 && r.bottom - r.top > 0 && r.left < f.right - 0.5 && r.right > f.left + 0.5 && r.top < f.bottom - 0.5 && r.bottom > f.top + 0.5)
          .map(([el]) => el.className || el.tagName);
      });
    await expect.poll(overlaps).toEqual([]);

    const box = await boxOf(frame), height = async (l: Locator) => (await boxOf(l)).height;
    await app.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await expect(bar).toHaveAttribute("data-shown", "false", { timeout: 10_000 });
    await expect.poll(() => height(bar)).toBeLessThan(20);
    const collapsed = await height(frame);
    await app.keyboard.press("ArrowRight");
    await expect(bar).toHaveAttribute("data-shown", "true");
    await expect.poll(() => height(frame)).toBeLessThan(collapsed - 20);
    await expect(bar).toHaveAttribute("data-shown", "false", { timeout: 10_000 });
    await app.mouse.move(box.x + box.width / 2, 2);
    await expect(bar).toHaveAttribute("data-shown", "true");
    await expect(bar.getByRole("button", { name: "Back" })).toBeVisible();

    await bar.locator(".party-badge").click();
    const panel = app.locator('.options-overlay[data-place="beside"]');
    await expect(panel).toBeVisible();
    await expect(panel.getByRole("heading", { name: "Watch Party" })).toBeVisible();
    const narrowed = await boxOf(frame);
    expect(narrowed.width).toBeLessThan(box.width - 100);
    expect((await boxOf(panel)).x).toBeGreaterThanOrEqual(narrowed.x + narrowed.width - 0.5);
    await expect.poll(overlaps).toEqual([]);
    await closeWith(app, "Escape", panel);

    await app.keyboard.press("c");
    await expect(bar).toContainText("CC button");
    await expect(app.locator(".options-overlay")).toHaveCount(0);
    await app.keyboard.press("Space");
    await expect.poll(() => commands.map((c) => c[0])).toContain("pauseVideo");
    await app.keyboard.press("Escape");
    await backToParty(app);
    await expect(frame).toHaveAttribute("src", /\/embed\/abc-DEF_123\?/);
  });

  test("a YouTube player whose start stops paused (autoplay refused, or a buffer that ends paused) is ready, not buffering (#383)", async ({ app }) => {
    await serveYouTube(app, { bufferThenPause: true });
    await watchPartyLink(app, "https://youtu.be/abc-DEF_123");
    await expect(app.locator(".player")).toHaveAttribute("data-started", "true");
    await expect(app.locator(".player")).toHaveAttribute("data-buffering", "false");
    await expect(app.locator(".player-status")).toHaveCount(0);
  });
});

test("Downloads with 50+ downloads: collapsed titles, totals, search, one-action deletes, remembered groups (#15)", async ({ app }) => {
  await app.goto("/fake.html?downloads=many");
  const openDownloads = async () => { await nav(app, "Library"); await app.getByRole("button", { name: /^Downloads/ }).first().click(); };
  await openDownloads();
  await expect(app.locator(".downloads-summary")).toContainText("75 downloads · 77.5 GB");
  await expect(app.getByRole("region", { name: "In progress" }).locator(".download-row")).toHaveCount(3);
  const titles = app.locator(".downloads-library .downloads-panel > .download-title");
  await expect(titles).toHaveCount(13);
  await expect(app.locator(".download-fold[data-open]")).toHaveCount(0);

  const show = titles.filter({ hasText: "Fieldwork" });
  await show.getByRole("button", { name: /^Fieldwork/ }).click();
  await expect(show.getByRole("button", { name: /^Season 1/ })).toBeVisible();
  await app.reload();
  await openDownloads();
  await expect(show.getByRole("button", { name: /^Season 1/ })).toBeVisible();

  const search = app.getByRole("searchbox", { name: "Search downloads" });
  await search.fill("blue h");
  await expect(titles).toHaveCount(1);
  await search.fill("");
  await app.getByRole("radio", { name: "In Progress" }).click();
  await expect(app.locator(".downloads-library")).toHaveCount(0);
  await app.getByRole("radio", { name: "All" }).click();

  await app.getByRole("button", { name: /^Delete All Watched \(9\)$/ }).click();
  await app.getByRole("button", { name: /^Click again: Delete All Watched/ }).click();
  await expect(app.locator(".downloads-summary")).toContainText("66 downloads");
  await expect(app.getByRole("button", { name: /^Delete All Watched/ })).toHaveCount(0);

  await app.getByRole("button", { name: "Select", exact: true }).click();
  await app.getByRole("checkbox", { name: "Select Northbound" }).check();
  await show.getByRole("checkbox", { name: "Select every episode of Season 2" }).check();
  const selectionBar = app.getByRole("region", { name: "Selection" });
  await expect(selectionBar).toContainText("4 selected");
  await selectionBar.getByRole("button", { name: "Delete", exact: true }).click();
  await selectionBar.getByRole("button", { name: "Click again: Delete", exact: true }).click();
  await expect(app.locator(".downloads-summary")).toContainText("62 downloads");
  await expect(titles.filter({ hasText: "Northbound" })).toHaveCount(0);
});

test("the player pins the window on top and locks it, P unpins, and leaving the player always unpins (#266)", async ({ app }) => {
  const told = () => app.evaluate(() => (window as unknown as { __window?: Record<string, unknown> }).__window ?? {});
  const player = await playGlassOrchard(app);
  await player.hover();
  await openPlayerMore(app, player);
  const pin = app.getByRole("menuitemcheckbox", { name: "Pin window on top" });
  await expect(pin).toHaveAttribute("aria-checked", "false");
  await pin.click();
  await expect(pin).toHaveAttribute("aria-checked", "true");
  await closeWith(app, "Escape", app.getByRole("menu"));
  const locked = { set_always_on_top: true, set_resizable: false, set_minimizable: false, set_maximizable: false };
  const unlocked = { set_always_on_top: false, set_resizable: true, set_minimizable: true, set_maximizable: true };
  await expect.poll(told).toEqual(locked);
  await expect(player.locator("[data-tauri-drag-region]")).toHaveCount(0);
  await expect(player.getByRole("button", { name: "Minimize" })).toBeDisabled();
  await expect(player.getByRole("button", { name: "Maximize" })).toBeDisabled();
  await expect(player.getByRole("button", { name: "Close" })).toBeEnabled();
  await expect(player).toContainText("Window pinned, press P to unpin");
  await app.keyboard.press("p");
  await expect.poll(told).toEqual(unlocked);
  await expect(player.locator("[data-tauri-drag-region]")).toHaveCount(2);
  await app.keyboard.press("p");
  await expect.poll(async () => (await told()).set_always_on_top).toBe(true);
  await player.getByRole("button", { name: "Back", exact: true }).click();
  await expect(player).toHaveCount(0);
  await expect.poll(told).toEqual(unlocked);
});

test.describe("stremio:// links (#163)", () => {
  const installs = (app: Page) => app.evaluate(() => (window as { __addonInstalls?: string[] }).__addonInstalls ?? []);
  const note = (app: Page) => app.locator('.toast[data-kind="link-note"]');
  const stremioState = (app: Page) => app.evaluate(() => (window as { __stremioLinks?: boolean[] }).__stremioLinks);

  test("an install that had them off keeps them off: a link only says how to turn them on (#428)", async ({ app }) => {
    await seedStorage(app, { "polar.prefs": { stremioLinks: false } });
    await deepLink(app, "stremio://addon.example.com/c0nf1g/manifest.json");
    await expect(note(app)).toContainText("Open Stremio links in Polarity");
    await expect(app.getByTestId("addon-offer")).toHaveCount(0);
    await expect.poll(() => stremioState(app)).toEqual([false]);
  });

  test("on by default (#428); turned off a link only says how to turn them on; each kind of link does its own thing", async ({ app }) => {
    await expect.poll(() => stremioState(app)).toEqual([true]);
    const settings = await openSettings(app, "Add-ons");
    const toggle = settings.getByRole("switch", { name: /^Open Stremio links in Polarity/ });
    await expect(toggle).toBeChecked();
    await toggle.click();
    await expect(toggle).not.toBeChecked();
    await settings.getByRole("button", { name: "Close settings" }).click();
    await deepLink(app, "stremio://addon.example.com/c0nf1g/manifest.json");
    await expect(note(app)).toContainText("Open Stremio links in Polarity");
    await expect(app.getByTestId("addon-offer")).toHaveCount(0);

    await openSettings(app, "Add-ons");
    await toggle.click();
    await expect(toggle).toBeChecked();
    await expect.poll(() => stremioState(app)).toEqual([true, false, true]);
    await settings.getByRole("button", { name: "Close settings" }).click();

    await deepLink(app, "stremio://addon.example.com/c0nf1g/manifest.json");
    const offer = app.getByRole("dialog", { name: "Install Linked Add-on?" });
    await expect(offer).toContainText("An add-on from an install link.");
    await expect(offer.getByTestId("addon-offer-url")).toHaveText("https://addon.example.com/c0nf1g/manifest.json");
    await offer.getByRole("button", { name: "Cancel" }).click();
    await expect(offer).toHaveCount(0);
    expect(await installs(app)).toEqual([]);

    await deepLink(app, "stremio://addon.example.com/c0nf1g/manifest.json");
    await offer.getByRole("button", { name: "Install" }).click();
    await expect(note(app)).toContainText("Linked Add-on is installed.");
    await expect(offer).toHaveCount(0);
    expect(await installs(app)).toEqual(["https://addon.example.com/c0nf1g/manifest.json"]);

    await deepLink(app, "stremio://broken.example.com/manifest.json");
    const broken = app.getByRole("dialog", { name: "Couldn't read this add-on" });
    await expect(broken).toBeVisible();
    await expect(broken.getByRole("button", { name: "Install" })).toHaveCount(0);
    await closeWith(app, "Escape", broken);

    await deepLink(app, "stremio:///detail/series/tt9200000/tt9200000:2:3");
    await expect(titleVisible(app, "Low Water Station")).toBeVisible();
    await expect(app.getByRole("radio", { name: "Season 2" })).toBeChecked();
    await expect(app.getByRole("dialog").filter({ has: app.getByRole("heading", { name: "Sources" }) })).toContainText("S2, E3");
    await expect(app.locator(".player")).toHaveCount(0);
    await app.keyboard.press("Escape");

    await deepLink(app, "stremio:///board");
    await expect(note(app)).toContainText("can't open this link");
    await expect(app.getByRole("navigation", { name: "Primary" }).getByRole("button", { name: "Home", exact: true })).toHaveAttribute("aria-current", "page");
  });
});

test("notifications: New episodes switched on, a new episode is one note, and its click opens the show (#209)", async ({ app }) => {
  const settings = await openSettings(app, "Notifications");
  const episodes = settings.getByRole("switch", { name: /^New episodes/ });
  await expect(episodes).not.toBeChecked();
  await episodes.click();
  await expect(episodes).toBeChecked();
  await settings.getByRole("button", { name: "Close settings" }).click();

  const show = await app.evaluate(async () => {
    type Video = { id: string; season: number; episode: number; released?: string };
    const invoke = (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a?: object) => Promise<unknown> } }).__TAURI_INTERNALS__.invoke;
    const first = ((await invoke("library_list")) as { id: string; type: string; name: string }[]).find((l) => l.type === "series")!;
    const out = ((await invoke("meta", { ty: "series", id: first.id })) as { videos: Video[] }).videos.filter((v) => v.released).sort((a, b) => Date.parse(a.released!) - Date.parse(b.released!));
    const last = out.at(-1)!;
    localStorage.setItem("polar.notifications.guest", JSON.stringify({ shows: { [first.id]: { known: out.slice(0, -1).map((v) => v.id), seasons: [...new Set(out.slice(0, -1).map((v) => v.season))], since: Date.parse(out[0].released!) } }, planned: {} }));
    return { id: first.id, name: first.name, code: `S${last.season} E${last.episode}` };
  });

  await app.clock.install();
  await app.reload();
  await app.clock.runFor(16_000);
  const notes = () => app.evaluate(() => ((window as { __notes?: unknown[] }).__notes ?? []) as { title: string; body: string; payload: string }[]);
  await expect.poll(async () => (await notes()).length).toBe(1);
  const [note] = await notes();
  expect(note.title).toBe(show.name);
  expect(note.body).toContain(show.code);
  expect(await app.evaluate((id) => JSON.parse(localStorage.getItem("polar.notifications.guest") ?? "{}").shows?.[id]?.notifiedDay, show.id)).toBeTruthy();

  const clickNote = (p: string) => app.evaluate((payload) => (window as unknown as { __polarFakeNoteClick: (p: string) => void }).__polarFakeNoteClick(payload), p);
  await clickNote(note.payload);
  await expect(app.locator(".detail-actions .detail-play")).toBeVisible();
  await clickNote('{"name":"settings","page":"account"}');
  await expect(app.getByRole("dialog", { name: /^Settings/ })).toHaveCount(0);

  await app.reload();
  await app.clock.runFor(16_000);
  await expect(app.locator("#root > *").first()).toBeAttached();
  await app.clock.runFor(2_000);
  expect(await notes()).toHaveLength(0);
});

test("a refused sign-in code empties the cells and says so until the next one is typed", async ({ app }) => {
  await app.goto("/fake.html?account=signed-out");
  await app.getByRole("textbox", { name: "Email address" }).fill("someone@example.com");
  await app.getByRole("button", { name: "Continue", exact: true }).click();
  const code = app.getByRole("textbox", { name: "Verification code" });
  await code.pressSequentially("000000");
  await expect(app.getByText("Oops! That’s incorrect.")).toBeVisible();
  await expect(code).toHaveValue("");
  await expect(app.locator(".code-input")).toHaveAttribute("data-wrong", "true");
  await code.pressSequentially("1");
  await expect(app.getByText("Oops! That’s incorrect.")).toHaveCount(0);
  await expect(app.locator(".code-input")).not.toHaveAttribute("data-wrong");
});

test.describe("signing in with another device (#133)", () => {
  test("signed out: the code waits for approval, then the app opens on the account", async ({ app }) => {
    await app.goto("/fake.html?account=signed-out");
    await app.getByRole("button", { name: "Sign in with another device" }).click();
    await expect(app.locator(".auth-device-code")).toHaveText(/^[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}$/);
    await expect(app.getByText(/Waiting for approval · the code expires in 4:5\d|5:00/)).toBeVisible();
    await app.evaluate(() => (globalThis as unknown as { __polarFakeTv: { answer(a: boolean): void } }).__polarFakeTv.answer(true));
    await expect(app.getByRole("navigation", { name: "Primary" })).toBeVisible({ timeout: 10_000 });
  });

  test("Settings → Account → Sign in a TV: the code, then Approve", async ({ app }) => {
    await app.goto("/fake.html?account=1");
    type Fake = { __polarFakeTv: { waiting(d: string): string; state(c: string): string } };
    const code = await app.evaluate(() => (globalThis as unknown as Fake).__polarFakeTv.waiting("Living room TV"));
    const settings = await openSettings(app);
    await expect(settings.getByRole("button", { name: "Account", exact: true })).toHaveCount(0);
    const footBtn = settings.locator(".t3s-sidebar-foot").getByRole("button");
    await footBtn.click();
    await expect(footBtn).toHaveAttribute("aria-current", "page");
    await settings.getByRole("button", { name: /^Sign in a TV/ }).click();
    const field = settings.getByRole("textbox", { name: "Code from the TV" });
    await field.fill("hjkm npq0");
    await expect(settings.getByText("That isn't a code from the TV.", { exact: false })).toBeVisible();
    await field.fill("stuv");
    await expect(settings.getByRole("button", { name: "Continue" })).toBeDisabled();
    await field.fill(code.toLowerCase());
    await expect(field).toHaveValue("HJKM-NPQR");
    await settings.getByRole("button", { name: "Continue" }).click();
    await expect(settings.getByText("Sign in on Living room TV?")).toBeVisible();
    await settings.getByRole("button", { name: "Approve" }).click();
    await expect(settings.getByRole("status").filter({ hasText: "Living room TV is signing in." })).toBeVisible();
    expect(await app.evaluate((c) => (globalThis as unknown as Fake).__polarFakeTv.state(c), code)).toBe("approved");
    await field.fill(code);
    await settings.getByRole("button", { name: "Continue" }).click();
    await expect(settings.getByText(/That code is wrong or has expired/)).toBeVisible();
  });
});

const DAY = 86_400_000;
const T = "2026-02-01T00:00:00Z";
const aniEntry = (id: number, status: string, progress: number, episodes: number | null, format: string, isAdult = false) => ({
  id, mediaId: 100 + id, status, progress, score: 0, repeat: 0, updatedAt: 1_700_000_000, createdAt: 1_690_000_000,
  media: { episodes, isAdult, format, title: { english: `Show ${id}` }, coverImage: {} },
});
const traktItem = (imdb: string | undefined, title: string) => ({ title, ids: { trakt: 1, ...(imdb ? { imdb } : {}) } });

type ServiceCase = {
  title: string; key: string; row: RegExp; importBtn: string; preview: string | RegExp; unlinked: RegExp;
  extraText?: string; runImport?: RegExp; link: () => Record<string, unknown>;
  api?: { url: string; revoke?: string; reply: (path: string, body: string) => unknown };
};

const SERVICES: ServiceCase[] = [
  {
    title: "Settings → Services: a linked AniList profile reads its list for the import, and unlinks (#83)",
    key: "polar.link.anilist.local", row: /^AniList/, importBtn: "Import List…",
    preview: /^1 show and 1 film on your list, 4 episodes and films watched\. 1 adult entry left out/,
    unlinked: /^Not set up in this build/,
    link: () => ({ token: "TOKEN.TOKENTOKEN.TOKENTOKEN", expiresAt: Date.now() + DAY, userId: 7, userName: "Lanternfield Fan", scoreFormat: "POINT_10", adult: false }),
    api: {
      url: "https://graphql.anilist.co/**",
      reply: (_, body) => ({
        data: body.includes("MediaListCollection")
          ? { MediaListCollection: { hasNextChunk: false, lists: [{ entries: [aniEntry(1, "CURRENT", 3, 12, "TV"), aniEntry(2, "COMPLETED", 1, 1, "MOVIE"), aniEntry(3, "PLANNING", 0, 24, "TV", true)] }] } }
          : { Page: { mediaList: [] } },
      }),
    },
  },
  {
    title: "Settings → Services: a linked MyAnimeList profile reads its list for the import, and unlinks (#84)",
    key: "polar.link.mal.local", row: /^MyAnimeList/, importBtn: "Import List…", extraText: "Uses the MyAnimeList API.",
    preview: /^1 show and 1 film on your list, 4 episodes and films watched\. 1 adult entry left out\.$/,
    unlinked: /signing in to MyAnimeList needs Polarity registered/,
    link: () => ({ token: "TOKEN", expiresAt: Date.now() + 20 * DAY, refreshToken: "REFRESH", refreshBy: Date.now() + 25 * DAY, userId: 77, userName: "Lanternfield Fan", scoreFormat: "POINT_10", adult: false }),
  },
  {
    title: "Settings → Services: a linked Trakt profile imports its watchlist and what it watched, and unlinks (#85)",
    key: "polar.link.trakt.local", row: /^Trakt/, importBtn: "Import from Trakt…",
    preview: "1 film and 1 show on your watchlist. 1 film and 2 episodes watched. 1 title without an IMDb page left out.",
    runImport: /^Added 2 titles to your library and 3 watched films and episodes\.$/,
    unlinked: /signing in to Trakt needs Polarity registered/,
    link: () => ({ token: "TOKEN", refreshToken: "REFRESH", expiresAt: Date.now() + 5 * DAY, slug: "lanternfield-fan", name: "Lanternfield Fan" }),
    api: {
      url: "https://api.trakt.tv/**", revoke: "/oauth/revoke",
      reply: (path) => ({
        "/sync/watchlist": [
          { type: "movie", listed_at: "2026-01-02T00:00:00.000Z", movie: traktItem("tt0000001", "Night Train") },
          { type: "show", listed_at: "2026-01-03T00:00:00.000Z", show: traktItem("tt0000002", "Harbour Lights") },
          { type: "movie", listed_at: "2026-01-04T00:00:00.000Z", movie: traktItem(undefined, "No Page") },
        ],
        "/sync/watched/movies": [{ plays: 1, last_watched_at: "2026-02-01T00:00:00.000Z", movie: traktItem("tt0000003", "Paper Moon Lane") }],
        "/sync/watched/shows": [{ plays: 2, last_watched_at: "2026-03-01T00:00:00.000Z", show: traktItem("tt0000002", "Harbour Lights"), seasons: [{ number: 1, episodes: [{ number: 1, last_watched_at: "2026-02-21T00:00:00.000Z" }, { number: 2 }] }] }],
        "/sync/last_activities": { all: "2026-03-01T00:00:00.000Z" },
      }[path] ?? {}),
    },
  },
  {
    title: "Settings → Services: a linked Simkl profile imports its Plan to Watch and what it watched, and unlinks (#86)",
    key: "polar.link.simkl.local", row: /^Simkl/, importBtn: "Import from Simkl…",
    preview: "2 titles on Plan to Watch. 1 film and 2 episodes watched. 1 title without an IMDb page or a Kitsu entry left out.",
    runImport: /^Added 2 titles to your library and 3 watched films and episodes\.$/,
    unlinked: /signing in to Simkl needs Polarity registered/,
    link: () => ({ token: "TOKEN", refreshToken: "REFRESH", expiresAt: Date.now() + 5 * DAY, account: 1, name: "Lanternfield Fan" }),
    api: {
      url: "https://api.simkl.com/**", revoke: "/oauth2/revoke",
      reply: (path) => ({
        "/sync/all-items/movies": { movies: [{ status: "plantowatch", added_to_watchlist_at: T, movie: { title: "Night Train", ids: { simkl: 1, imdb: "tt0000001" } } }, { status: "completed", last_watched_at: T, movie: { title: "Paper Moon Lane", ids: { simkl: 2, imdb: "tt0000003" } } }, { status: "plantowatch", movie: { title: "No Page", ids: { simkl: 3 } } }] },
        "/sync/all-items/shows": { shows: [{ status: "watching", show: { title: "Harbour Lights", ids: { simkl: 4, imdb: "tt0000002" } }, seasons: [{ number: 1, episodes: [{ number: 1, watched_at: T }, { number: 2, watched_at: T }] }] }] },
        "/sync/all-items/anime": { anime: [{ status: "plantowatch", show: { title: "Paper Kites", ids: { simkl: 5, kitsu: 5 } } }] },
        "/sync/activities": { all: T },
      }[path] ?? {}),
    },
  },
];

for (const svc of SERVICES) {
  test(svc.title, async ({ app }) => {
    const link = svc.link(), asked: { path: string; auth: string }[] = [];
    await seedStorage(app, { [svc.key]: link }, false);
    if (svc.api) {
      const api = svc.api;
      await app.route(api.url, async (route) => {
        const path = new URL(route.request().url()).pathname;
        asked.push({ path, auth: route.request().headers()["authorization"] ?? "" });
        await route.fulfill({ json: api.reply(path, route.request().postData() ?? "") });
      });
    }
    await app.reload();
    const settings = await openSettings(app, "Services"), row = settings.getByRole("button", { name: svc.row });
    await expect(row).toContainText("Linked");
    await row.click();
    await expect(settings.getByText("Linked as")).toContainText("Lanternfield Fan");
    if (svc.extraText) await expect(settings.getByText(svc.extraText)).toBeVisible();
    await settings.getByRole("button", { name: svc.importBtn }).click();
    await expect(settings.getByText(svc.preview)).toBeVisible();
    const importBtn = settings.getByRole("button", { name: "Import", exact: true });
    if (svc.runImport) { await importBtn.click(); await expect(settings.getByText(svc.runImport)).toBeVisible(); }
    else await expect(importBtn).toBeEnabled();
    if (svc.api) {
      const authed = svc.api.revoke ? asked.filter((a) => a.path.startsWith("/sync/")) : asked;
      expect(authed.length).toBeGreaterThan(0);
      expect(authed.every((a) => a.auth === `Bearer ${link.token}`)).toBe(true);
    }
    await settings.getByRole("button", { name: "Unlink" }).click();
    await expect(row).toContainText("Off");
    await expect(settings.getByText(svc.unlinked)).toBeVisible();
    if (svc.api?.revoke) expect(asked.some((a) => a.path === svc.api!.revoke)).toBe(true);
    expect(await app.evaluate((k) => localStorage.getItem(k), svc.key)).toBeNull();
  });
}

test("in a narrow window nothing in the player's bars overlaps, the title is cut short and every control stays in its one row (#396)", async ({ app }) => {
  await openTitle(app, "Series", "Fieldwork");
  await app.locator(".episode-card-main:not([disabled])").first().click();
  const player = await expectPlayer(app), dock = app.locator(".player-dock");
  await expect(player).toHaveAttribute("data-dock", "true");
  const long = "An Invented Episode Title That Goes On and On Well Past the Width of Any Window Someone Might Use";
  await app.locator(".player-title-episode").evaluate((el, t) => (el.textContent = `S1:E1 · ${t}`), long);
  await app.locator(".player-title-name").evaluate((el, t) => (el.textContent = t), long);

  for (const width of [700, 860, 960, 1160, 1400, 1600]) {
    await app.setViewportSize({ width, height: 800 });
    await app.mouse.move(300, 300);
    await app.mouse.move(310, 310);
    await expect(player).toHaveAttribute("data-chrome", "true");
    await expect.poll(() => barOverlaps(app), `at ${width} px`).toEqual([]);
    for (const line of [".player-title-episode", ".player-title-name"])
      expect(await app.locator(line).evaluate((el) => el.scrollWidth > el.clientWidth && getComputedStyle(el).textOverflow), `${line} is cut short at ${width} px`).toBe("ellipsis");
    expect(await dock.locator("button, input").evaluateAll((els) => [...new Set(els.map((el) => Math.round(el.getBoundingClientRect().top + el.getBoundingClientRect().height / 2)))]), `one row at ${width} px`).toHaveLength(1);
    await expect(dock.getByRole("slider", { name: "Volume" })).toBeVisible();
  }
  await expect(app.locator(".player-top").getByRole("button", { name: /^(Mute|More|Pin window|Crop:)/ })).toHaveCount(0);
  await openPlayerMore(app, player);
  const fillItem = app.getByRole("menuitemcheckbox", { name: /^Crop:/ });
  await expect(fillItem).toHaveAttribute("aria-checked", "false");
  await fillItem.click();
  await expect(player).toHaveAttribute("data-fill", "true");
  await expect(fillItem).toHaveAttribute("aria-checked", "true");
  await closeWith(app, "Escape", app.getByRole("menu"));
  await expect(player).toHaveCount(1);
});

test("subtitle Font starts at From the subtitles; a picked font is kept (#347)", async ({ app }) => {
  let settings = await openSettings(app, "Subtitles & Audio", "Subtitle Style");
  const font = () => settings.getByRole("combobox", { name: "Subtitle font" });
  await expect(font()).toHaveText(/From the subtitles/);
  await font().click();
  await app.getByRole("option", { name: "Segoe UI", exact: true }).click();
  await expect(font()).toHaveText(/^Segoe UI/);
  await settings.getByRole("button", { name: "Close settings" }).click();
  settings = await openSettings(app, "Subtitles & Audio", "Subtitle Style");
  await expect(font()).toHaveText(/^Segoe UI/);
});

test("the sleep timer counts down by the clock, offers +15 min in its last minute, then pauses and offers Resume (#270)", async ({ app }) => {
  await app.clock.install();
  await app.reload();
  const player = await playGlassOrchard(app);
  await openPlayerMore(app, player);
  await app.getByRole("menuitem", { name: "Sleep Timer" }).click();
  const set = (await app.evaluate(() => Date.now())) + 1000;
  await app.clock.pauseAt(set);
  const at = async (ms: number) => { await app.clock.setSystemTime(set + ms); await app.clock.runFor(1500); };
  await app.locator(".options-overlay[data-open=true]").getByRole("radio", { name: "15 minutes" }).click();
  await expect(player.getByRole("timer")).toHaveText("15:00");

  await at(14 * 60_000);
  const prompt = player.getByRole("alertdialog", { name: "Sleep timer" });
  await expect(prompt).toBeVisible();
  await prompt.getByRole("button", { name: "+15 min" }).click();
  await expect(prompt).toHaveCount(0);
  await expect(player.getByRole("timer")).toHaveText(/^1[56]:\d\d$/);

  await at(31 * 60_000);
  const ended = player.getByRole("dialog", { name: "Sleep timer ended" });
  await expect(ended).toBeVisible();
  expect(await player.locator("video").evaluate((v: HTMLVideoElement) => v.paused)).toBe(true);
  await ended.getByRole("button", { name: "Resume" }).click();
  await expect(ended).toHaveCount(0);
  await expect(player.getByRole("timer")).toHaveCount(0);
});
