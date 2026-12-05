import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { act } from "react";
import { CardMenuHost, cardMenu } from "../../src/components/CardMenu";
import { ContinueRow } from "../../src/desk/Rows";
import { api } from "../../src/lib/api";
import {
  clearDismissedContinue,
  resetContinuePrefs,
  togglePinContinue,
} from "../../src/lib/library/continuePrefs";
import { keys } from "../../src/lib/net/queries";
import type { MetaPreview, Progress } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { byText, click, tick, unmountRendered } from "./render";

function makeProgress(
  metaId: string,
  name: string,
  position: number,
  duration: number,
  updatedAt: number,
  extra: Partial<Progress> = {},
): Progress {
  return {
    metaId,
    videoId: extra.videoId ?? metaId,
    type: extra.type ?? "movie",
    name,
    position,
    duration,
    updatedAt,
    ...extra,
  };
}

const FOUR_ITEMS: Progress[] = [
  makeProgress("tt001", "Zephyr", 1000, 4000, 4000), // 25%, most recent
  makeProgress("tt002", "Arrival", 3400, 4000, 3000), // 85%, almost done
  makeProgress("tt003", "Dune", 2000, 4000, 2000), // 50%
  makeProgress("tt004", "Andor", 500, 0, 1000, { type: "series", videoId: "tt004:1:3", season: 1, episode: 3 }), // 0 duration
];

function cardTitles(container: HTMLElement): string[] {
  return [...container.querySelectorAll<HTMLButtonElement>(".dk-cw-art")].map((b) =>
    (b.getAttribute("aria-label") ?? "").replace(/^About /, ""),
  );
}

async function openContextMenuOn(el: Element) {
  await act(async () => {
    el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 80, clientY: 80 }));
  });
  await tick(25);
  return document.querySelector("[role=menu]")!;
}

beforeEach(() => {
  localStorage.clear();
  resetContinuePrefs();
  clearDismissedContinue();
});

afterEach(async () => {
  await unmountRendered();
  clearDismissedContinue();
  resetContinuePrefs();
  localStorage.clear();
});

describe("Continue Watching pin, sort, and undo dismiss UI", () => {
  test("hides sort selector when fewer than 4 items exist and shows it at 4+ items", async () => {
    const three = FOUR_ITEMS.slice(0, 3);
    const view = await renderWithQuery(<ContinueRow />, {
      router: true,
      seed: [
        [keys.continue, three],
        [keys.history, three],
      ],
    });
    expect(view.container.querySelectorAll(".dk-cw")).toHaveLength(3);
    expect(view.container.querySelector(".dk-cw-sort")).toBeNull();

    await act(async () => {
      view.qc.setQueryData(keys.continue, FOUR_ITEMS);
      view.qc.setQueryData(keys.history, FOUR_ITEMS);
    });
    await tick(20);

    const sortGroup = view.container.querySelector(".dk-cw-sort");
    expect(sortGroup).not.toBeNull();
    const labels = [...sortGroup!.querySelectorAll("button")].map((b) => b.textContent);
    expect(labels).toEqual(["Recent", "Almost done", "A-Z"]);
    expect(byText(sortGroup!, "button", "Recent")?.getAttribute("aria-pressed")).toBe("true");
  });

  test("sort pill reorders cards in DOM across Recent, Almost done, and A-Z", async () => {
    const { container } = await renderWithQuery(<ContinueRow />, {
      router: true,
      seed: [
        [keys.continue, FOUR_ITEMS],
        [keys.history, FOUR_ITEMS],
      ],
    });

    // Initial order: Recent (updatedAt desc)
    expect(cardTitles(container)).toEqual(["Zephyr", "Arrival", "Dune", "Andor"]);

    // Switch to Almost done: Arrival (85%), Dune (50%), Zephyr (25%), Andor (0 duration)
    await click(byText(container, ".dk-cw-sort-btn", "Almost done"));
    await tick(20);
    expect(byText(container, ".dk-cw-sort-btn", "Almost done")?.getAttribute("aria-pressed")).toBe("true");
    expect(cardTitles(container)).toEqual(["Arrival", "Dune", "Zephyr", "Andor"]);

    // Switch to A-Z
    await click(byText(container, ".dk-cw-sort-btn", "A-Z"));
    await tick(20);
    expect(cardTitles(container)).toEqual(["Andor", "Arrival", "Dune", "Zephyr"]);

    // Switch back to Recent
    await click(byText(container, ".dk-cw-sort-btn", "Recent"));
    await tick(20);
    expect(cardTitles(container)).toEqual(["Zephyr", "Arrival", "Dune", "Andor"]);
  });

  test("CardMenu offers Pin to Front / Unpin on Continue Watching cards, moves pinned card first with badge, and omits pin on regular cards", async () => {
    const plainMovie: MetaPreview = { id: "tt999", type: "movie", name: "Plain Film" };
    const { container } = await renderWithQuery(
      <>
        <ContinueRow />
        <button data-testid="plain-card" {...cardMenu(plainMovie)}>Plain Film</button>
        <CardMenuHost />
      </>,
      {
        router: true,
        seed: [
          [keys.continue, FOUR_ITEMS],
          [keys.history, FOUR_ITEMS],
        ],
      },
    );

    // No pin badges initially
    expect(container.querySelectorAll(".dk-cw-pin-badge")).toHaveLength(0);

    // Regular poster card does not offer Pin to Front
    let menu = await openContextMenuOn(container.querySelector("[data-testid='plain-card']")!);
    let labels = [...menu.querySelectorAll("[role^=menuitem]")].map((i) => i.textContent);
    expect(labels).not.toContain("Pin to Front");
    expect(labels).not.toContain("Unpin");

    // Right-click 3rd Continue Watching card ("Dune") -> Pin to Front sits beside Remove from Continue Watching
    const duneCard = container.querySelectorAll(".dk-cw")[2]!;
    menu = await openContextMenuOn(duneCard);
    labels = [...menu.querySelectorAll("[role^=menuitem]")].map((i) => i.textContent);
    const pinIdx = labels.indexOf("Pin to Front");
    const removeIdx = labels.indexOf("Remove from Continue Watching");
    expect(pinIdx).toBeGreaterThan(-1);
    expect(removeIdx).toBe(pinIdx + 1);

    // Click Pin to Front -> Dune jumps to index 0 and shows the pin badge
    await click(byText(menu, "[role=menuitem]", "Pin to Front"));
    await tick(25);
    expect(cardTitles(container)).toEqual(["Dune", "Zephyr", "Arrival", "Andor"]);
    const firstCard = container.querySelectorAll(".dk-cw")[0]!;
    expect(firstCard.getAttribute("data-pinned")).toBe("true");
    expect(firstCard.querySelector(".dk-cw-pin-badge")).not.toBeNull();
    expect(container.querySelectorAll(".dk-cw-pin-badge")).toHaveLength(1);

    // Even under A-Z sort, pinned Dune stays at index 0
    await click(byText(container, ".dk-cw-sort-btn", "A-Z"));
    await tick(20);
    expect(cardTitles(container)).toEqual(["Dune", "Andor", "Arrival", "Zephyr"]);

    // Right-clicking Dune again offers Unpin; clicking it unpins and removes badge
    menu = await openContextMenuOn(container.querySelectorAll(".dk-cw")[0]!);
    labels = [...menu.querySelectorAll("[role^=menuitem]")].map((i) => i.textContent);
    expect(labels).toContain("Unpin");
    expect(labels).not.toContain("Pin to Front");

    await click(byText(menu, "[role=menuitem]", "Unpin"));
    await tick(25);
    expect(container.querySelectorAll(".dk-cw-pin-badge")).toHaveLength(0);
    expect(cardTitles(container)).toEqual(["Andor", "Arrival", "Dune", "Zephyr"]);
  });

  test("removing a Continue Watching item shows Undo toast and clicking Undo restores the dismissed item", async () => {
    let liveList: Progress[] = [...FOUR_ITEMS.slice(0, 1)]; // Single item — also verifies toast survives empty row!
    const continueSpy = spyOn(api, "continueWatching").mockImplementation(async () => [...liveList]);
    const historySpy = spyOn(api, "watchHistory").mockImplementation(async () => [...liveList]);
    const saveManySpy = spyOn(api, "saveProgressMany").mockImplementation(async (rows) => {
      const removed = new Set(rows.filter((r) => r.position === 0).map((r) => r.videoId));
      liveList = liveList.filter((p) => !removed.has(p.videoId));
    });
    const saveSpy = spyOn(api, "saveProgress").mockImplementation(async (entry) => {
      liveList = [entry, ...liveList.filter((p) => p.videoId !== entry.videoId)];
    });

    try {
      togglePinContinue("tt001");
      const { container, qc } = await renderWithQuery(
        <>
          <ContinueRow />
          <CardMenuHost />
        </>,
        {
          router: true,
          seed: [
            [keys.continue, [...liveList]],
            [keys.history, [...liveList]],
          ],
        },
      );

      expect(cardTitles(container)).toEqual(["Zephyr"]);

      // Right-click Zephyr -> Remove from Continue Watching
      const menu = await openContextMenuOn(container.querySelector(".dk-cw")!);
      await click(byText(menu, "[role=menuitem]", "Remove from Continue Watching"));
      await tick(40);
      await qc.invalidateQueries({ queryKey: keys.continue });
      await tick(40);

      // Row is now hidden, yet Undo toast remains mounted and visible!
      expect(container.querySelector(".dk-row-cw")).toBeNull();
      const toast = document.querySelector(".toast[data-kind='continue-dismissed']");
      expect(toast).not.toBeNull();
      expect(toast!.textContent).toContain('Removed "Zephyr" from Continue Watching');

      // Click Undo -> restores exact Progress via api.saveProgress and brings card back
      await click(byText(toast!, "button", "Undo"));
      await tick(50);

      expect(saveSpy).toHaveBeenCalledTimes(1);
      expect(saveSpy).toHaveBeenCalledWith(FOUR_ITEMS[0]);
      expect(cardTitles(container)).toEqual(["Zephyr"]);
      // Pin badge is also intact after restore!
      expect(container.querySelector(".dk-cw-pin-badge")).not.toBeNull();
    } finally {
      continueSpy.mockRestore();
      historySpy.mockRestore();
      saveManySpy.mockRestore();
      saveSpy.mockRestore();
    }
  });
});
