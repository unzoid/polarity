import { afterAll, afterEach, expect, jest, test } from "bun:test";
import { readFileSync } from "node:fs";
import { LookaheadRow } from "../../src/screens/settings/AdvancedPage";
import { settingDef } from "../../src/lib/settings/catalog";
import { getPrefs, setPrefs } from "../../src/lib/settings/prefs";
import { renderWithQuery } from "./helpers";
import { advanceTimers, click, flushFake, stubTauriInvoke, tick } from "./render";

let reader: "reading" | null = null;
const restoreInvoke = stubTauriInvoke(async (cmd) => (cmd === "mpv_lookahead" && getPrefs().cropMode !== "fit" && getPrefs().autocropLookahead ? reader : null));
afterAll(() => restoreInvoke());
afterEach(() => jest.useRealTimers());
const READING = "Reading ahead in the video playing now.";

test("Look ahead for bar changes: caption stays the same text on and off, status on its own block line (#345)", async () => {
  setPrefs({ cropMode: "bars", autocropLookahead: false });
  reader = "reading";
  const { container } = await renderWithQuery(<LookaheadRow hasMpv />);
  const caption = () => container.querySelector(".settings-row-caption")!;
  const status = () => caption().querySelector(".settings-row-status")?.textContent ?? null;
  const ownText = () => [...caption().childNodes].filter((n) => n.nodeType === Node.TEXT_NODE).map((n) => n.textContent).join("");
  const base = settingDef("autocropLookahead").caption!;

  await tick(0);
  expect([ownText(), status()]).toEqual([base, null]);
  await click(container.querySelector("[data-setting=autocropLookahead]"));
  await tick(0);
  expect([getPrefs().autocropLookahead, ownText(), status()]).toEqual([true, base, READING]);
  expect(readFileSync("src/styles/screens.css", "utf8")).toMatch(/\.settings-row-status \{\s*display: block;/);
});

test("Look ahead for bar changes: status follows the setting immediately, never showing stale answers (#345)", async () => {
  jest.useFakeTimers();
  setPrefs({ cropMode: "bars", autocropLookahead: true });
  reader = "reading";
  const { container } = await renderWithQuery(<LookaheadRow hasMpv />);
  const row = () => container.querySelector("[data-setting=autocropLookahead]");
  const status = () => container.querySelector(".settings-row-status")?.textContent ?? null;
  await flushFake();
  expect(status()).toBe(READING);

  for (let i = 0; i < 3; i++) {
    await click(row());
    expect([getPrefs().autocropLookahead, status()]).toEqual([false, null]);
    await flushFake();
    expect(status()).toBeNull();
    await click(row());
    await flushFake();
    expect(status()).toBe(READING);
  }

  await click(row());
  await flushFake();
  reader = null;
  await click(row());
  expect(status()).toBeNull();
  await flushFake();
  expect(status()).toBeNull();
  reader = "reading";
  await advanceTimers(600);
  expect(status()).toBe(READING);

  reader = null;
  await click(row());
  await click(row());
  await flushFake();
  expect(status()).toBeNull();
});
