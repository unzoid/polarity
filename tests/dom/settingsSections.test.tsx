import { afterEach, beforeEach, expect, test } from "bun:test";
import { act } from "react";
import { SettingsOverlay } from "../../src/components/SettingsOverlay";
import { keys } from "../../src/lib/net";
import { PAGE_SECTIONS, sectionOf } from "../../src/lib/settings/pages";
import { closeSettings, openSettings } from "../../src/lib/settings/overlay";
import { renderWithQuery } from "./helpers";
import { tick } from "./render";

const realScroll = Element.prototype.scrollIntoView;
let scrolled: Element[] = [];
beforeEach(() => {
  scrolled = [];
  Element.prototype.scrollIntoView = function (this: Element) {
    scrolled.push(this);
  };
});
afterEach(() => {
  Element.prototype.scrollIntoView = realScroll;
  closeSettings();
});
const dialog = () => document.querySelector<HTMLElement>(".t3s")!;
const headings = () => [...dialog().querySelectorAll(".settings-section-title")].map((h) => h.textContent);
const nextFrame = () => act(async () => new Promise<void>((r) => requestAnimationFrame(() => r())));

test("Desktop Settings shows a page's sections one after another, with no section list to drill into", async () => {
  await renderWithQuery(<SettingsOverlay />, { seed: [[keys.settings, {}]], account: "signed-out" });
  await act(async () => openSettings("playback"));
  await tick(0);

  expect(headings()).toEqual(PAGE_SECTIONS.playback!.map((s) => s.label));
  expect(dialog().querySelector('[data-setting="autoPickSource"]')).not.toBeNull();
  expect(dialog().querySelector('[data-setting="wheelAction"]')).not.toBeNull();
  expect(dialog().querySelector(".t3s-subnav, .t3s-crumb-link")).toBeNull();
});

test("Opening Settings at a setting inside a section shows that row on its page and marks it", async () => {
  await renderWithQuery(<SettingsOverlay />, { seed: [[keys.settings, {}]], account: "signed-out" });
  await act(async () => openSettings("browsing", { settingId: "hideEpisodeThumbs" }));
  await tick(0);
  await nextFrame();

  expect(dialog().querySelector(".t3s-crumb-page")!.textContent).toBe("Browsing");
  expect(headings()).toEqual(PAGE_SECTIONS.browsing!.map((s) => s.label));
  const row = dialog().querySelector('[data-setting="hideEpisodeThumbs"]')!;
  expect(row.hasAttribute("data-search-hit")).toBe(true);
  expect(scrolled).toContain(row);
});

test("A setting whose row isn't shown opens its page at the section that holds it", async () => {
  await renderWithQuery(<SettingsOverlay />, { seed: [[keys.settings, { showCardRatings: false }]], account: "signed-out" });
  await act(async () => openSettings("browsing", { settingId: "cardRatingPosition" }));
  await tick(0);
  await nextFrame();

  const home = sectionOf("browsing", "cardRatingPosition")!;
  expect(dialog().querySelector('[data-setting="cardRatingPosition"]')).toBeNull();
  expect(scrolled.at(-1)).toBe(dialog().querySelector(`[data-section="${home.id}"]`)!);
});

test("Opening Settings at a setting before the page's data has loaded still lands on it once it does", async () => {
  const { qc } = await renderWithQuery(<SettingsOverlay />, { account: "signed-out" });
  await act(async () => openSettings("browsing", { settingId: "hideEpisodeThumbs" }));
  await tick(0);
  await nextFrame();
  expect(dialog().querySelector('[data-setting="hideEpisodeThumbs"]')).toBeNull();

  await act(async () => qc.setQueryData(keys.settings, {}));
  await tick(0);

  const row = dialog().querySelector('[data-setting="hideEpisodeThumbs"]')!;
  expect(row.hasAttribute("data-search-hit")).toBe(true);
  expect(scrolled).toContain(row);
});
