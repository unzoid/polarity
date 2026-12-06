import { afterEach, describe, expect, test } from "bun:test";
import { act } from "react";
import { DeskApp, openAppShortcuts } from "../../src/desk/DeskApp";
import { DeskMy } from "../../src/desk/DeskMy";
import { PickForMeDialog } from "../../src/desk/PickForMeDialog";
import { clearRecentCommands } from "../../src/lib/commands/palette";
import { closePickForMe, isPickForMeOpen } from "../../src/lib/library/picker";
import { keys } from "../../src/lib/net";
import { MOD } from "../../src/lib/platform/device";
import { addToQueue, clearQueue, getPlayQueue } from "../../src/lib/playback/playQueue";
import { RouterProvider, useRouter, type Route } from "../../src/lib/router";
import { closeSettings, openSettings, resetPrefs } from "../../src/lib/settings";
import type { LibraryItem, Progress, Settings } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { byText, click, press, typeInput, unmountRendered } from "./render";

const modEvent = (key: string, extra: Partial<KeyboardEventInit> = {}) =>
  new KeyboardEvent("keydown", {
    key,
    ctrlKey: MOD === "Ctrl",
    metaKey: MOD === "Meta",
    bubbles: true,
    cancelable: true,
    ...extra,
  });

const SAVED: LibraryItem[] = [
  { id: "tt9400001", type: "movie", name: "Harbour Lights", addedAt: 400 },
  { id: "tt9400002", type: "movie", name: "Glass Meridian", addedAt: 300 },
  { id: "tt9400003", type: "series", name: "The Long Orbit", addedAt: 200 },
];

const HISTORY: Progress[] = [];

const SETTINGS_SEED: Partial<Settings> = {
  colorScheme: "dark",
  hideEpisodeThumbs: false,
  reduceMotion: "system",
};

let latestRoute: Route | null = null;

function DummyScreen({ route }: { route: Route }) {
  latestRoute = useRouter().current;
  return (
    <div data-testid={`screen-${route.name}`}>
      <input data-testid="typing-input" type="text" />
      <textarea data-testid="typing-textarea" />
      <select data-testid="typing-select">
        <option value="a">A</option>
      </select>
      <div data-testid="typing-editable" contentEditable suppressContentEditableWarning />
    </div>
  );
}

function DummySettings() {
  return null;
}

function mountDeskApp(initial: Route[] = [{ name: "calendar" }], saved: LibraryItem[] = SAVED) {
  return renderWithQuery(
    <RouterProvider initial={initial}>
      <DeskApp Screen={DummyScreen} Settings={DummySettings} />
    </RouterProvider>,
    {
      account: "signed-out",
      seed: [
        [keys.library, saved],
        [keys.history, HISTORY],
        [keys.continue, []],
        [["downloads"], []],
        [keys.settings, SETTINGS_SEED],
      ],
    },
  );
}

afterEach(async () => {
  await unmountRendered();
  closePickForMe();
  closeSettings();
  clearRecentCommands();
  clearQueue();
  resetPrefs();
  latestRoute = null;
});

describe("Desktop QOL glue integration", () => {
  test("app-wide ? shortcut toggles ShortcutsHud in DeskApp and ignores typing, settings, and player", async () => {
    const { container } = await mountDeskApp();

    // Pressing ? opens ShortcutsHud instantaneously
    expect(document.querySelector(".shud-dialog")).toBeNull();
    await press("?", document.body);
    const hud = document.querySelector<HTMLElement>(".shud-dialog");
    expect(hud).not.toBeNull();
    expect(hud?.getAttribute("role")).toBe("dialog");
    expect(document.getElementById("shud-title")?.textContent).toBe("Keyboard Shortcuts");

    // Pressing ? again closes ShortcutsHud
    await press("?", hud!);
    expect(document.querySelector(".shud-dialog")).toBeNull();

    // Reopen via programmatic helper openAppShortcuts() and dismiss with Escape
    await act(async () => openAppShortcuts());
    const hudAgain = document.querySelector<HTMLElement>(".shud-dialog");
    expect(hudAgain).not.toBeNull();
    await press("Escape", hudAgain!);
    expect(document.querySelector(".shud-dialog")).toBeNull();

    // Typing inside input, textarea, select, or contentEditable must NOT open ShortcutsHud
    const input = container.querySelector<HTMLInputElement>("[data-testid='typing-input']")!;
    const textarea = container.querySelector<HTMLTextAreaElement>("[data-testid='typing-textarea']")!;
    const select = container.querySelector<HTMLSelectElement>("[data-testid='typing-select']")!;
    const editable = container.querySelector<HTMLDivElement>("[data-testid='typing-editable']")!;

    for (const el of [input, textarea, select, editable]) {
      await press("?", el);
      expect(document.querySelector(".shud-dialog")).toBeNull();
    }

    // Settings overlay open must NOT open ShortcutsHud
    await act(async () => openSettings("controls"));
    await press("?", document.body);
    expect(document.querySelector(".shud-dialog")).toBeNull();
    await act(async () => closeSettings());

    // Player active must NOT open ShortcutsHud
    await unmountRendered();
    await mountDeskApp([
      { name: "calendar" },
      { name: "player", type: "movie", metaId: "tt9400001", videoId: "tt9400001" },
    ]);
    await press("?", document.body);
    expect(document.querySelector(".shud-dialog")).toBeNull();
  });

  test("DeskMy renders quiet Pick for me button only when saved.length >= 2 and opens PickForMeDialog", async () => {
    // Only 1 saved item -> button hidden
    const single = await renderWithQuery(
      <>
        <DeskMy chrome="nav" />
        <PickForMeDialog />
      </>,
      {
        account: "signed-out",
        router: true,
        seed: [
          [keys.library, [SAVED[0]]],
          [keys.history, []],
          [keys.continue, []],
          [["downloads"], []],
        ],
      },
    );
    expect([...single.container.querySelectorAll("button.dk-text-btn")].some((b) => b.textContent?.trim() === "Pick for me")).toBe(false);
    await single.unmount();

    // 3 saved items -> quiet Pick for me button renders and opens PickForMeDialog
    const { container } = await renderWithQuery(
      <>
        <DeskMy chrome="nav" />
        <PickForMeDialog />
      </>,
      {
        account: "signed-out",
        router: true,
        seed: [
          [keys.library, SAVED],
          [keys.history, []],
          [keys.continue, []],
          [["downloads"], []],
        ],
      },
    );

    const pickBtn = byText(container, "button.dk-text-btn", "Pick for me");
    expect(pickBtn).not.toBeNull();
    expect(isPickForMeOpen()).toBe(false);

    await click(pickBtn);
    expect(isPickForMeOpen()).toBe(true);
    const dialog = document.querySelector<HTMLElement>(".dk-pick-dlg");
    expect(dialog).not.toBeNull();
    expect(document.getElementById("dk-pick-title")?.textContent).toBe("Pick For Me");
  });

  test("CommandPalette in DeskApp executes Pick Something to Watch, Keyboard Shortcuts, and Play Up Next Queue", async () => {
    await mountDeskApp();

    // 1. Pick Something to Watch via roulette keyword
    await act(async () => void window.dispatchEvent(modEvent("p")));
    let input = document.querySelector<HTMLInputElement>(".dk-cmd-input")!;
    expect(input).not.toBeNull();
    await typeInput(input, "roulette");
    const pickCmd = document.querySelector<HTMLButtonElement>("[data-cmd-id='action:pick-for-me']");
    expect(pickCmd).not.toBeNull();
    await click(pickCmd);

    expect(document.querySelector(".dk-cmd-panel")).toBeNull();
    expect(isPickForMeOpen()).toBe(true);
    expect(document.querySelector(".dk-pick-dlg")).not.toBeNull();
    await act(async () => closePickForMe());

    // 2. Keyboard Shortcuts via "?" search query (must NOT trigger ? global shortcut while typing in palette input)
    await act(async () => void window.dispatchEvent(modEvent("p")));
    input = document.querySelector<HTMLInputElement>(".dk-cmd-input")!;
    await typeInput(input, "keyboard shortcuts");
    const shortcutsCmd = document.querySelector<HTMLButtonElement>("[data-cmd-id='action:keyboard-shortcuts']");
    expect(shortcutsCmd).not.toBeNull();
    await click(shortcutsCmd);

    expect(document.querySelector(".dk-cmd-panel")).toBeNull();
    expect(document.querySelector(".shud-dialog")).not.toBeNull();
    await press("Escape", document.querySelector(".shud-dialog")!);
    expect(document.querySelector(".shud-dialog")).toBeNull();

    // 3. Play Up Next Queue appears only when queue is non-empty and plays first queued item
    await act(async () => void window.dispatchEvent(modEvent("p")));
    expect(document.querySelector("[data-cmd-id='action:play-queue']")).toBeNull();
    await press("Escape", document.querySelector(".dk-cmd-input")!);

    await act(async () => {
      addToQueue({ metaId: "tt9400001", type: "movie", name: "Harbour Lights", videoId: "tt9400001" });
    });
    expect(getPlayQueue()).toHaveLength(1);

    await act(async () => void window.dispatchEvent(modEvent("p")));
    input = document.querySelector<HTMLInputElement>(".dk-cmd-input")!;
    await typeInput(input, "up next queue");
    const queueCmd = document.querySelector<HTMLButtonElement>("[data-cmd-id='action:play-queue']");
    expect(queueCmd).not.toBeNull();
    await click(queueCmd);

    expect(getPlayQueue()).toHaveLength(0);
    expect(latestRoute).toMatchObject({ name: "player", type: "movie", metaId: "tt9400001", videoId: "tt9400001" });
  });
});
