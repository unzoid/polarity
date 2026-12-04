import { afterEach, expect, test } from "bun:test";
import { act } from "react";
import { SettingsOverlay } from "../../src/components/SettingsOverlay";
import { keys } from "../../src/lib/net";
import { closeSettings, openSettings } from "../../src/lib/settings/overlay";
import { renderWithQuery } from "./helpers";
import { byText, click, press, tick, typeInput } from "./render";

// #341: a search result's row is highlighted once, when opened from search, never again for that search.
const hits = () => document.querySelectorAll("[data-search-hit]").length;
const nav = (label: string) => byText(document, ".t3s-nav-item", label);
async function search(text: string) {
  const field = document.querySelector<HTMLInputElement>(".t3s-search input")!;
  await typeInput(field, text);
  await press("Enter", field);
  await tick(40);
}

afterEach(() => closeSettings());

test("Settings search: an interrupted highlight doesn't come back with the page or the next opening", async () => {
  await renderWithQuery(<SettingsOverlay />, { seed: [[keys.settings, {}]], account: "signed-out" });
  await act(async () => openSettings("playback"));
  await tick(20);

  await search("Pause when minimized");
  expect(hits()).toBe(1);
  const row = document.querySelector("[data-search-hit]")!;
  await act(async () => void row.dispatchEvent(new Event("animationcancel")));
  expect(row.hasAttribute("data-search-hit")).toBe(false);

  await search("Pause when minimized");
  expect(hits()).toBe(1);
  await click(nav("Subtitles & Audio"));
  await tick(40);
  await click(nav("Playback"));
  await tick(40);
  expect(hits()).toBe(0);

  await search("Pause when minimized");
  expect(hits()).toBe(1);
  await act(async () => closeSettings());
  await tick(20);
  await act(async () => openSettings());
  await tick(40);
  expect(hits()).toBe(0);

  await search("Pause when minimized");
  expect(hits()).toBe(1);
  await tick(1500);
  expect(hits()).toBe(0);
});
