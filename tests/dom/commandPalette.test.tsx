import { afterEach, describe, expect, test } from "bun:test";
import { act, useEffect, useRef, useState } from "react";
import { CommandPalette } from "../../src/desk/CommandPalette";
import { clearRecentCommands } from "../../src/lib/commands/palette";
import { createPlaylist, deletePlaylists, usePlaylists } from "../../src/lib/library";
import { useOpenFilesOpen, setOpenFilesOpen } from "../../src/lib/localFiles";
import { keys } from "../../src/lib/net";
import { MOD } from "../../src/lib/platform/device";
import { RouterProvider, useRouter, type Route } from "../../src/lib/router";
import { actionFor, closeSettings, getPrefs, isSettingsOpen, openSettings, resetPrefs, useSettingsOverlay } from "../../src/lib/settings";
import type { LibraryItem, Progress, Settings } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { click, press, tick, typeInput, unmountRendered } from "./render";

const modEvent = (key: string, extra: Partial<KeyboardEventInit> = {}) =>
  new KeyboardEvent("keydown", {
    key,
    ctrlKey: MOD === "Ctrl",
    metaKey: MOD === "Meta",
    bubbles: true,
    cancelable: true,
    ...extra,
  });

const seedProgress: Progress[] = [
  {
    metaId: "tt9200001",
    videoId: "tt9200001:2:4",
    type: "series",
    name: "Low Water Station",
    season: 2,
    episode: 4,
    episodeTitle: "High Tide",
    position: 1500,
    duration: 2400,
    updatedAt: 2000,
  },
];

const seedLibrary: LibraryItem[] = [
  { id: "tt9100001", type: "movie", name: "The Glass Orchard", addedAt: 500 },
];

const seedSettings: Partial<Settings> = {
  colorScheme: "dark",
  hideEpisodeThumbs: false,
  reduceMotion: "system",
};

function PaletteHarness({ initialRoute }: { initialRoute?: Route[] }) {
  const [open, setOpen] = useState(false);
  const [homeView, setHomeView] = useState<string>("all");
  const [searched, setSearched] = useState(0);
  const openerRef = useRef<HTMLButtonElement>(null);

  return (
    <RouterProvider initial={initialRoute}>
      <HarnessInner
        open={open}
        setOpen={setOpen}
        homeView={homeView}
        setHomeView={setHomeView}
        searched={searched}
        setSearched={setSearched}
        openerRef={openerRef}
      />
    </RouterProvider>
  );
}

function HarnessInner({
  open,
  setOpen,
  homeView,
  setHomeView,
  searched,
  setSearched,
  openerRef,
}: {
  open: boolean;
  setOpen: React.Dispatch<React.SetStateAction<boolean>>;
  homeView: string;
  setHomeView: (v: string) => void;
  searched: number;
  setSearched: React.Dispatch<React.SetStateAction<number>>;
  openerRef: React.RefObject<HTMLButtonElement | null>;
}) {
  const { current } = useRouter();
  const overlay = useSettingsOverlay();
  const openFiles = useOpenFilesOpen();
  const playing = current.name === "player";

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (playing || isSettingsOpen() || e.defaultPrevented) return;
      if (actionFor(e, "app") !== "commandPalette") return;
      e.preventDefault();
      setOpen((v) => !v);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [playing, setOpen]);

  return (
    <div>
      <button ref={openerRef} type="button" data-testid="opener">
        Opener
      </button>
      <output data-testid="route">{JSON.stringify(current)}</output>
      <output data-testid="home-view">{homeView}</output>
      <output data-testid="searched">{searched}</output>
      <output data-testid="settings-overlay">{JSON.stringify({ open: overlay.open, page: overlay.page })}</output>
      <output data-testid="open-files">{String(openFiles)}</output>
      <CommandPalette
        open={open && !playing}
        onClose={() => setOpen(false)}
        onHomeView={(v) => setHomeView(v.kind === "type" ? v.type : v.kind)}
        onSearch={() => setSearched((n) => n + 1)}
      />
    </div>
  );
}

afterEach(async () => {
  await unmountRendered();
  closeSettings();
  setOpenFilesOpen(false);
  clearRecentCommands();
  resetPrefs();
});

describe("CommandPalette DOM behavior", () => {
  const seed = () =>
    [
      [keys.continue, seedProgress],
      [keys.library, seedLibrary],
      [["downloads"], []],
      [keys.settings, seedSettings],
    ] as const;

  test("opens with Ctrl/Cmd+P and Ctrl/Cmd+Shift+K, focuses input, and restores focus on Escape", async () => {
    const { container } = await renderWithQuery(<PaletteHarness />, { seed: seed() });
    const opener = container.querySelector<HTMLButtonElement>("[data-testid='opener']")!;
    await act(async () => opener.focus());
    expect(document.activeElement).toBe(opener);

    // Open with Mod+P
    await act(async () => void window.dispatchEvent(modEvent("p")));
    const dialog = document.querySelector("[role='dialog'][aria-label='Command palette']");
    expect(dialog).not.toBeNull();
    const input = dialog!.querySelector<HTMLInputElement>("input[role='combobox']")!;
    expect(document.activeElement).toBe(input);

    // Shows Continue Watching with the episode code and a progress bar
    const cwRow = dialog!.querySelector("[data-cmd-id='cw:tt9200001:tt9200001:2:4']")!;
    expect(cwRow).not.toBeNull();
    expect(cwRow.querySelector(".dk-cmd-meta.tabular")?.textContent).toBe("S2:E4");
    expect(cwRow.querySelector<HTMLElement>(".dk-cmd-progress > i")?.style.width).toBe("63%");

    // Escape closes and restores focus to opener
    await press("Escape", input);
    expect(document.querySelector("[role='dialog'][aria-label='Command palette']")).toBeNull();
    expect(document.activeElement).toBe(opener);

    // Open with Mod+Shift+K
    await act(async () => void window.dispatchEvent(modEvent("K", { shiftKey: true })));
    expect(document.querySelector("[role='dialog'][aria-label='Command palette']")).not.toBeNull();
  });

  test("does NOT hijack shortcut while video player or settings overlay is active", async () => {
    await renderWithQuery(
      <PaletteHarness initialRoute={[{ name: "player", type: "movie", metaId: "tt1", videoId: "tt1" }]} />,
      { seed: seed() },
    );
    await act(async () => void window.dispatchEvent(modEvent("p")));
    expect(document.querySelector("[role='dialog'][aria-label='Command palette']")).toBeNull();

    // When settings is open, shortcut does not hijack
    await renderWithQuery(<PaletteHarness />, { seed: seed() });
    await act(async () => openSettings("playback"));
    await act(async () => void window.dispatchEvent(modEvent("p")));
    expect(document.querySelector("[role='dialog'][aria-label='Command palette']")).toBeNull();
  });

  test("filters by typing, navigates with ArrowDown/ArrowUp wrapping, and executes with Enter", async () => {
    const { container } = await renderWithQuery(<PaletteHarness />, { seed: seed() });
    await act(async () => void window.dispatchEvent(modEvent("p")));

    const input = document.querySelector<HTMLInputElement>(".dk-cmd-input")!;
    await typeInput(input, "orchard");

    const options = [...document.querySelectorAll<HTMLButtonElement>(".dk-cmd-item")];
    expect(options.length).toBeGreaterThan(0);
    expect(options[0].dataset.cmdId).toBe("lib:tt9100001");
    expect(options[0].getAttribute("aria-selected")).toBe("true");
    // Highlighted match characters rendered inside <mark>
    expect(options[0].querySelectorAll("mark.dk-cmd-mark").length).toBeGreaterThan(0);

    // Clear query and test ArrowUp wrapping from 0 -> last, ArrowDown wrapping last -> 0
    await typeInput(input, "");
    const allOptions = [...document.querySelectorAll<HTMLButtonElement>(".dk-cmd-item")];
    expect(allOptions.length).toBeGreaterThan(3);

    await press("ArrowDown", input);
    expect(allOptions[1].getAttribute("aria-selected")).toBe("true");
    expect(input.getAttribute("aria-activedescendant")).toBe("dk-cmd-opt-1");

    await press("ArrowUp", input);
    expect(allOptions[0].getAttribute("aria-selected")).toBe("true");

    await press("ArrowUp", input);
    expect(allOptions[allOptions.length - 1].getAttribute("aria-selected")).toBe("true");

    await press("ArrowDown", input);
    expect(allOptions[0].getAttribute("aria-selected")).toBe("true");

    // Search for Continue Watching title and press Enter -> navigates to player
    await typeInput(input, "low water");
    await press("Enter", input);
    expect(document.querySelector(".dk-cmd-panel")).toBeNull();
    const route = JSON.parse(container.querySelector("[data-testid='route']")!.textContent!);
    expect(route).toMatchObject({ name: "player", type: "series", metaId: "tt9200001", videoId: "tt9200001:2:4" });
  });

  test("Tab and Shift+Tab cycle scope filter pills while keeping input focused", async () => {
    await renderWithQuery(<PaletteHarness />, { seed: seed() });
    await act(async () => void window.dispatchEvent(modEvent("p")));

    const input = document.querySelector<HTMLInputElement>(".dk-cmd-input")!;
    const activeScope = () => document.querySelector<HTMLButtonElement>(".dk-cmd-scope[aria-selected='true']")?.textContent;

    expect(activeScope()).toBe("All");

    await press("Tab", input);
    expect(activeScope()).toBe("Library");
    expect(document.activeElement).toBe(input);

    await press("Tab", input);
    expect(activeScope()).toBe("Navigate");

    await press("Tab", input);
    expect(activeScope()).toBe("Settings");

    await press("Tab", input);
    expect(activeScope()).toBe("Actions");

    // Shift+Tab cycles backward
    const shiftTab = new KeyboardEvent("keydown", { key: "Tab", shiftKey: true, bubbles: true, cancelable: true });
    await act(async () => void input.dispatchEvent(shiftTab));
    expect(activeScope()).toBe("Settings");
  });

  test("opens Settings deep-link, toggles Quick Actions, and tracks Recent commands", async () => {
    const { container } = await renderWithQuery(<PaletteHarness />, { seed: seed() });

    // 1. Settings deep-link
    await act(async () => void window.dispatchEvent(modEvent("p")));
    let input = document.querySelector<HTMLInputElement>(".dk-cmd-input")!;
    await typeInput(input, "hwdec");
    expect(document.querySelector<HTMLButtonElement>(".dk-cmd-item")?.dataset.cmdId).toBe("set:hwdec");
    await press("Enter", input);

    const overlay = JSON.parse(container.querySelector("[data-testid='settings-overlay']")!.textContent!);
    expect(overlay).toEqual({ open: true, page: "advanced" });
    await act(async () => closeSettings());

    // 2. Quick toggle: Hide Watched Titles
    expect(getPrefs().hideWatched).toBe(false);
    await act(async () => void window.dispatchEvent(modEvent("p")));
    input = document.querySelector<HTMLInputElement>(".dk-cmd-input")!;
    await typeInput(input, "hide watched");
    await press("Enter", input);
    expect(getPrefs().hideWatched).toBe(true);

    // 3. Re-opening shows recent commands at the very top
    await act(async () => void window.dispatchEvent(modEvent("p")));
    const firstSection = document.querySelector(".dk-cmd-section-title")?.textContent;
    expect(firstSection).toBe("Recent");
    const firstItem = document.querySelector<HTMLButtonElement>(".dk-cmd-item");
    expect(firstItem?.dataset.cmdId).toBe("action:toggle-hide-watched");

    // 4. Playlist navigation via click
    let pl: ReturnType<typeof createPlaylist> = null;
    await act(async () => {
      pl = createPlaylist("Weekend Watch");
    });
    try {
      await tick(10);
      input = document.querySelector<HTMLInputElement>(".dk-cmd-input")!;
      await typeInput(input, "Weekend Watch");
      const plRow = document.querySelector<HTMLButtonElement>(`[data-cmd-id='pl:${pl!.id}']`)!;
      expect(plRow).not.toBeNull();
      await click(plRow);
      const route = JSON.parse(container.querySelector("[data-testid='route']")!.textContent!);
      expect(route).toEqual({ name: "playlist", id: pl!.id });
    } finally {
      if (pl) await act(async () => void deletePlaylists([pl!.id]));
    }
  });

  test("pointer hover ignores stationary cursor and selects only on actual pointer movement", async () => {
    await renderWithQuery(<PaletteHarness />, { seed: seed() });
    await act(async () => void window.dispatchEvent(modEvent("p")));

    const options = [...document.querySelectorAll<HTMLButtonElement>(".dk-cmd-item")];
    expect(options[0].getAttribute("aria-selected")).toBe("true");

    // First synthetic pointermove initializes reference without stealing keyboard selection
    await act(async () => {
      options[2].dispatchEvent(new MouseEvent("pointermove", { clientX: 200, clientY: 200, bubbles: true }));
    });
    expect(options[0].getAttribute("aria-selected")).toBe("true");

    // Stationary pointer at same coords still does not steal selection
    await act(async () => {
      options[2].dispatchEvent(new MouseEvent("pointermove", { clientX: 200, clientY: 200, bubbles: true }));
    });
    expect(options[0].getAttribute("aria-selected")).toBe("true");

    // Real pointer movement selects the hovered row
    await act(async () => {
      options[2].dispatchEvent(new MouseEvent("pointermove", { clientX: 215, clientY: 240, bubbles: true }));
    });
    expect(options[2].getAttribute("aria-selected")).toBe("true");
  });
});
