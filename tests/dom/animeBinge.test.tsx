import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { act } from "react";
import { CardMenuHost } from "../../src/components/CardMenu";
import { EpisodeGrid } from "../../src/desk/EpisodeGrid";
import type { EpisodeFlags } from "../../src/lib/anime";
import { clearEpisodeBatchUndo } from "../../src/lib/anime/bingePlan";
import { api } from "../../src/lib/api";
import type { Meta, Progress, Video } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { byText, click, render, tick, typeInput, unmountRendered } from "./render";

function makeMeta(count: number, startEp = 1): Meta {
  const videos: Video[] = Array.from({ length: count }, (_, i) => ({
    id: `tt9901200:1:${startEp + i}`,
    season: 1,
    episode: startEp + i,
    title: `The Lantern's Road, Part ${startEp + i}`,
    released: "2020-01-01T00:00:00.000Z",
  }));
  return {
    id: "tt9901200",
    type: "series",
    name: "Lanternfield Chronicle",
    runtime: "24 min",
    videos,
  };
}

async function openContextMenuOn(el: Element) {
  await act(async () => {
    el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 120, clientY: 120 }));
  });
  await tick(25);
  return document.querySelector("[role=menu]");
}

async function submitForm(form: HTMLFormElement) {
  await act(async () => {
    form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  });
  await tick(25);
}

beforeEach(() => {
  clearEpisodeBatchUndo();
});

afterEach(async () => {
  await unmountRendered();
  clearEpisodeBatchUndo();
});

describe("EpisodeGrid anime binge power features", () => {
  test("binge estimate displays remaining watch time and updates with filler time saved when Hide filler toggles", async () => {
    const meta = makeMeta(10);
    const progress = new Map<string, Progress>([
      [
        "tt9901200:1:1",
        { metaId: meta.id, videoId: "tt9901200:1:1", type: "series", name: meta.name, position: 1400, duration: 1440, updatedAt: 1 },
      ],
      [
        "tt9901200:1:2",
        { metaId: meta.id, videoId: "tt9901200:1:2", type: "series", name: meta.name, position: 720, duration: 1440, updatedAt: 2 },
      ],
    ]);
    const flags = new Map<number, EpisodeFlags>([
      [4, { filler: true, recap: false }],
      [5, { filler: true, recap: false }],
      [6, { filler: true, recap: false }],
    ]);

    await render(
      <EpisodeGrid
        meta={meta}
        episodes={meta.videos}
        totalCount={10}
        watchedTotal={1}
        progress={progress}
        runtime="24m"
        flagFor={(v) => flags.get(v.episode)}
        onPlay={() => {}}
      />,
    );

    // Remaining: Ep 2 (12m) + Ep 3..10 (8 * 24m = 192m) = 204m = 3h 24m
    const readout = () => document.querySelector("[data-testid='binge-estimate']");
    expect(readout()).not.toBeNull();
    expect(readout()!.textContent).toContain("~3h 24m left");
    expect(document.querySelector("[data-testid='binge-filler-saved']")).toBeNull();

    // Toggle Hide filler -> skips Ep 4, 5, 6 (72m = 1h 12m saved); remaining becomes 132m = 2h 12m
    await click(document.querySelector<HTMLButtonElement>("[aria-label='Hide filler episodes']")!);
    expect(readout()!.textContent).toContain("~2h 12m left");
    expect(document.querySelector("[data-testid='binge-filler-saved']")?.textContent).toContain("1h 12m filler skipped");

    // Toggle back off -> filler saved disappears and total restores
    await click(document.querySelector<HTMLButtonElement>("[aria-label='Show filler episodes']")!);
    expect(readout()!.textContent).toContain("~3h 24m left");
    expect(document.querySelector("[data-testid='binge-filler-saved']")).toBeNull();
  });

  test("Jump-to-Ep input appears for long shows, focuses and highlights matching tile, handles misses, and Escape blurs without leaking", async () => {
    const shortMeta = makeMeta(12);
    const { rerender } = await render(
      <EpisodeGrid meta={shortMeta} episodes={shortMeta.videos} totalCount={12} progress={new Map()} onPlay={() => {}} />,
    );
    expect(document.querySelector(".dk-epg-goto-input")).toBeNull();

    // Long show (120 episodes starting at continuous Ep 501..620)
    const longMeta = makeMeta(120, 501);
    const numbers = new Map(longMeta.videos.map((v, i) => [v.id, 501 + i]));
    let parentEscapes = 0;
    const onDocKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") parentEscapes++;
    };
    document.addEventListener("keydown", onDocKeyDown);

    try {
      await rerender(
        <EpisodeGrid
          meta={longMeta}
          episodes={longMeta.videos}
          totalCount={1200}
          numbers={numbers}
          progress={new Map()}
          runtime="24m"
          onPlay={() => {}}
        />,
      );

      const input = document.querySelector<HTMLInputElement>(".dk-epg-goto-input")!;
      expect(input).not.toBeNull();
      expect(input.getAttribute("inputmode")).toBe("numeric");

      // Jump to Ep 517 -> finds tile in virtualized grid, focuses it, and marks data-jumped="true"
      await typeInput(input, "517");
      await submitForm(input.closest("form")!);

      const tile517 = document.querySelector<HTMLButtonElement>("button.dk-epg-tile[data-ep-id='tt9901200:1:517']");
      expect(tile517).not.toBeNull();
      expect(tile517!.getAttribute("data-jumped")).toBe("true");
      expect(document.activeElement).toBe(tile517);

      // Jump to out-of-range Ep 999 -> sets data-miss and status hint
      await typeInput(input, "999");
      await submitForm(input.closest("form")!);
      expect(input.closest(".dk-epg-goto")?.hasAttribute("data-miss")).toBe(true);
      expect(document.querySelector(".dk-epg-goto-hint")?.textContent).toContain("Ep 999");

      // Escape inside Jump input clears and blurs without reaching document listener
      await act(async () => {
        input.focus();
        input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      });
      await tick(15);
      expect(input.value).toBe("");
      expect(document.activeElement).not.toBe(input);
      expect(parentEscapes).toBe(0);
    } finally {
      document.removeEventListener("keydown", onDocKeyDown);
    }
  });

  test("right-clicking Ep 5 offers Mark Ep 1–5 as Watched, saves batch, shows Undo toast, and Undo restores exact prior progress", async () => {
    const meta = makeMeta(8);
    const ep1Watched: Progress = {
      metaId: meta.id,
      videoId: "tt9901200:1:1",
      type: "series",
      name: meta.name,
      season: 1,
      episode: 1,
      position: 1440,
      duration: 1440,
      updatedAt: 10,
    };
    const ep2InProgress: Progress = {
      metaId: meta.id,
      videoId: "tt9901200:1:2",
      type: "series",
      name: meta.name,
      season: 1,
      episode: 2,
      position: 600,
      duration: 1440,
      updatedAt: 42,
    };
    const progress = new Map<string, Progress>([
      [ep1Watched.videoId, ep1Watched],
      [ep2InProgress.videoId, ep2InProgress],
    ]);

    const savedBatches: Progress[][] = [];
    const saveManySpy = spyOn(api, "saveProgressMany").mockImplementation(async (rows) => {
      savedBatches.push(rows);
    });

    try {
      await renderWithQuery(
        <>
          <EpisodeGrid
            meta={meta}
            episodes={meta.videos}
            totalCount={8}
            watchedTotal={1}
            progress={progress}
            runtime="24m"
            onPlay={() => {}}
          />
          <CardMenuHost />
        </>,
        { router: true },
      );

      // Ep 1 has no earlier unwatched episodes -> menu should NOT include "Mark Ep 1–1 as Watched"
      const tile1 = document.querySelector<HTMLButtonElement>("button.dk-epg-tile[data-ep-id='tt9901200:1:1']")!;
      let menu = await openContextMenuOn(tile1);
      expect(menu).not.toBeNull();
      let labels = [...menu!.querySelectorAll("[role^=menuitem]")].map((m) => m.textContent);
      expect(labels.some((l) => l?.includes("Mark Ep 1–"))).toBe(false);

      // Right-click Ep 5 -> menu offers "Mark Ep 1–5 as Watched"
      const tile5 = document.querySelector<HTMLButtonElement>("button.dk-epg-tile[data-ep-id='tt9901200:1:5']")!;
      menu = await openContextMenuOn(tile5);
      expect(menu).not.toBeNull();
      const markUpToItem = byText(menu!, "[role=menuitem]", "Mark Ep 1–5 as Watched");
      expect(markUpToItem).not.toBeNull();

      // Click "Mark Ep 1–5 as Watched" -> saves Ep 2, 3, 4, 5 as watched in one batch
      await click(markUpToItem!);
      await tick(40);

      expect(savedBatches).toHaveLength(1);
      expect(savedBatches[0]!.map((r) => r.videoId)).toEqual([
        "tt9901200:1:2",
        "tt9901200:1:3",
        "tt9901200:1:4",
        "tt9901200:1:5",
      ]);
      expect(savedBatches[0]!.every((r) => r.position > 0 && r.position === r.duration)).toBe(true);

      // Undo toast appears with count and Undo action
      const toast = document.querySelector(".toast[data-kind='episode-batch-watched']");
      expect(toast).not.toBeNull();
      expect(toast!.textContent).toContain("Marked 4 episodes as watched");

      // Click Undo -> restores exact prior progress (Ep 2 back to 600/1440 @42, Ep 3-5 back to position 0)
      const undoBtn = byText(toast!, "button", "Undo");
      expect(undoBtn).not.toBeNull();
      await click(undoBtn!);
      await tick(40);

      expect(savedBatches).toHaveLength(2);
      expect(savedBatches[1]!).toHaveLength(4);
      expect(savedBatches[1]![0]).toEqual(ep2InProgress);
      expect(savedBatches[1]![1]!.videoId).toBe("tt9901200:1:3");
      expect(savedBatches[1]![1]!.position).toBe(0);
      expect(savedBatches[1]![2]!.videoId).toBe("tt9901200:1:4");
      expect(savedBatches[1]![2]!.position).toBe(0);
      expect(savedBatches[1]![3]!.videoId).toBe("tt9901200:1:5");
      expect(savedBatches[1]![3]!.position).toBe(0);
    } finally {
      saveManySpy.mockRestore();
    }
  });
});
