import { afterEach, expect, jest, test } from "bun:test";
import { act } from "react";
import { SettingsOverlay } from "../../src/components/SettingsOverlay";
import { keys } from "../../src/lib/net";
import { closeSettings, openSettings } from "../../src/lib/settings/overlay";
import { renderWithQuery } from "./helpers";
import { advanceTimers, byText, click, flushMicrotasks, press, typeInput } from "./render";

// #341: a search result's row is highlighted once, when opened from search, never again for that search.
const hits = () => document.querySelectorAll("[data-search-hit]").length;
const nav = (label: string) => byText(document, ".t3s-nav-item", label);
const nextFrame = () => act(async () => new Promise<void>((r) => requestAnimationFrame(() => r())));
async function search(text: string) {
  const field = document.querySelector<HTMLInputElement>(".t3s-search input")!;
  await typeInput(field, text);
  await press("Enter", field);
  await nextFrame();
  await flushMicrotasks();
}

afterEach(() => {
  jest.useRealTimers();
  closeSettings();
});

test("Settings search: an interrupted highlight doesn't come back with the page or the next opening", async () => {
  jest.useFakeTimers();
  await renderWithQuery(<SettingsOverlay />, { seed: [[keys.settings, {}]], account: "signed-out" });
  await act(async () => openSettings("playback"));
  await flushMicrotasks();

  await search("Pause when minimized");
  expect(hits()).toBe(1);
  const row = document.querySelector("[data-search-hit]")!;
  await act(async () => void row.dispatchEvent(new Event("animationcancel")));
  expect(row.hasAttribute("data-search-hit")).toBe(false);

  await search("Pause when minimized");
  expect(hits()).toBe(1);
  await click(nav("Subtitles & Audio"));
  await nextFrame();
  await click(nav("Playback"));
  await nextFrame();
  expect(hits()).toBe(0);

  await search("Pause when minimized");
  expect(hits()).toBe(1);
  await act(async () => closeSettings());
  await nextFrame();
  await act(async () => openSettings());
  await nextFrame();
  expect(hits()).toBe(0);

  await search("Pause when minimized");
  expect(hits()).toBe(1);
  await advanceTimers(1500);
  expect(hits()).toBe(0);
});
