import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterAll, expect, test } from "bun:test";
import { act } from "react";
import { EpisodeGrid } from "../../src/desk/EpisodeGrid";
import { cancelAllBatches } from "../../src/lib/library";
import { setRemoveDelayForTests, type Download } from "../../src/lib/library/downloads";
import type { Meta, Progress, Video } from "../../src/lib/types";
import { click, press, render, stubTauriInvoke, waitFor } from "./render";

const restoreRemoveDelay = setRemoveDelayForTests(0);
afterAll(() => restoreRemoveDelay());

const sampleMeta = (count = 8): Meta => ({
  id: "tt9990001",
  type: "series",
  name: "Lanternfield Chronicle",
  runtime: "24 min",
  videos: Array.from({ length: count }, (_, i) => ({
    id: `tt9990001:1:${i + 1}`,
    season: 1,
    episode: i + 1,
    title: `Episode ${i + 1}`,
    released: i === 4 ? "2099-01-01T00:00:00.000Z" : "2020-01-01T00:00:00.000Z", // ep 5 is unreleased
  })),
});

function fireMouseClick(el: Element, init: MouseEventInit = {}) {
  return act(async () => {
    el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0, ...init }));
  });
}

function firePointer(el: EventTarget, type: string, init: PointerEventInit = {}) {
  return act(async () => {
    const Ev = typeof PointerEvent !== "undefined" ? PointerEvent : MouseEvent;
    el.dispatchEvent(new Ev(type, { bubbles: true, cancelable: true, button: 0, pointerId: 1, ...init }));
  });
}

const tileEls = () => [...document.querySelectorAll<HTMLButtonElement>(".dk-epg-tile")];
const selectedNums = () =>
  tileEls()
    .filter((t) => t.hasAttribute("data-selected"))
    .map((t) => t.querySelector(".dk-epg-num, .dk-epg-next-num span")?.textContent?.trim());

test("normal click plays episode and does not show selection dock; Shift+Click selects range without playing", async () => {
  const meta = sampleMeta(8);
  const played: string[] = [];
  await render(
    <EpisodeGrid
      meta={meta}
      episodes={meta.videos}
      progress={new Map()}
      onPlay={(v) => played.push(v.id)}
    />,
  );

  // Normal click plays normally (zero regression)
  await click(tileEls()[0]!);
  expect(played).toEqual(["tt9990001:1:1"]);
  expect(document.querySelector(".dk-epg-dock")).toBeNull();

  // Shift+Click on Ep 2 enters selection mode without playing
  await fireMouseClick(tileEls()[1]!, { shiftKey: true });
  expect(played).toEqual(["tt9990001:1:1"]);
  expect(selectedNums()).toEqual(["2"]);
  expect(document.querySelector(".dk-epg-dock-count")?.textContent).toBe("1 selected");

  // Shift+Click on Ep 7 selects contiguous range 2..7 while skipping unreleased Ep 5
  await fireMouseClick(tileEls()[6]!, { shiftKey: true });
  expect(played).toEqual(["tt9990001:1:1"]);
  expect(selectedNums()).toEqual(["2", "3", "4", "6", "7"]);
  expect(document.querySelector(".dk-epg-dock-count")?.textContent).toBe("5 selected");

  // Unreleased tile (Ep 5) is disabled and cannot be selected
  expect(tileEls()[4]!.disabled).toBe(true);
  expect(tileEls()[4]!.hasAttribute("data-selected")).toBe(false);
});

test("Ctrl+Click toggles individual tiles and updates anchor for Shift+Click", async () => {
  const meta = sampleMeta(8);
  const played: string[] = [];
  await render(
    <EpisodeGrid meta={meta} episodes={meta.videos} progress={new Map()} onPlay={(v) => played.push(v.id)} />,
  );

  // Ctrl+Click Ep 2 and Ep 6
  await fireMouseClick(tileEls()[1]!, { ctrlKey: true });
  await fireMouseClick(tileEls()[5]!, { metaKey: true });
  expect(played).toEqual([]);
  expect(selectedNums()).toEqual(["2", "6"]);

  // Shift+Ctrl+Click Ep 8 adds range 6..8 while keeping Ep 2
  await fireMouseClick(tileEls()[7]!, { shiftKey: true, ctrlKey: true });
  expect(selectedNums()).toEqual(["2", "6", "7", "8"]);

  // Ctrl+Click Ep 2 removes only Ep 2
  await fireMouseClick(tileEls()[1]!, { ctrlKey: true });
  expect(selectedNums()).toEqual(["6", "7", "8"]);
});

test("Select toggle pill enables click-to-toggle, quick pills (Unwatched/All/None), and Escape clears without leaking to parent", async () => {
  const meta = sampleMeta(6);
  const progress = new Map<string, Progress>([
    ["tt9990001:1:1", { metaId: meta.id, videoId: "tt9990001:1:1", type: "series", name: meta.name, position: 1400, duration: 1440, updatedAt: 1 }],
  ]);
  const played: string[] = [];
  let parentEscapes = 0;
  const onParentEscape = (e: KeyboardEvent) => {
    if (e.key === "Escape") parentEscapes++;
  };
  document.addEventListener("keydown", onParentEscape);

  try {
    await render(
      <EpisodeGrid meta={meta} episodes={meta.videos} progress={progress} onPlay={(v) => played.push(v.id)} />,
    );

    // Activate via Select toggle pill
    await click(document.querySelector<HTMLButtonElement>("[aria-label='Select episodes']")!);
    expect(document.querySelector(".dk-epg-dock")).not.toBeNull();

    // Regular click toggles tile instead of playing
    await click(tileEls()[1]!);
    expect(played).toEqual([]);
    expect(selectedNums()).toEqual(["2"]);

    // Quick pill: Unwatched selects all unwatched playable tiles (2, 3, 4, 6; skips watched 1 and unreleased 5)
    const unwatchedBtn = [...document.querySelectorAll<HTMLButtonElement>(".dk-epg-pick")].find((b) => b.textContent === "Unwatched")!;
    await click(unwatchedBtn);
    expect(selectedNums()).toEqual(["2", "3", "4", "6"]);

    // Quick pill: All selects all playable tiles (1, 2, 3, 4, 6)
    const allBtn = [...document.querySelectorAll<HTMLButtonElement>(".dk-epg-pick")].find((b) => b.textContent === "All")!;
    await click(allBtn);
    expect(selectedNums()).toEqual(["1", "2", "3", "4", "6"]);

    // Quick pill: None clears selection while staying in Select mode
    const noneBtn = [...document.querySelectorAll<HTMLButtonElement>(".dk-epg-pick")].find((b) => b.textContent === "None")!;
    await click(noneBtn);
    expect(selectedNums()).toEqual([]);
    expect(document.querySelector(".dk-epg-dock")).not.toBeNull();

    // Escape clears selection mode AND prevents parent dialog from receiving Escape
    const ev = await press("Escape");
    expect(ev.defaultPrevented).toBe(true);
    expect(parentEscapes).toBe(0);
    expect(document.querySelector(".dk-epg-dock")).toBeNull();

    // Subsequent Escape (when no longer selecting) reaches parent normally
    await press("Escape");
    expect(parentEscapes).toBe(1);
  } finally {
    document.removeEventListener("keydown", onParentEscape);
  }
});

test("pointer drag-paint with Shift selects contiguous range, ends when buttons released outside window, and suppresses play on release", async () => {
  const meta = sampleMeta(8);
  const played: string[] = [];
  await render(
    <EpisodeGrid meta={meta} episodes={meta.videos} progress={new Map()} onPlay={(v) => played.push(v.id)} />,
  );

  const tiles = tileEls();
  await firePointer(tiles[1]!, "pointerdown", { shiftKey: true, pointerId: 1, buttons: 1 });
  await firePointer(tiles[2]!, "pointermove", { shiftKey: true, pointerId: 1, buttons: 1 });
  await firePointer(tiles[3]!, "pointermove", { shiftKey: true, pointerId: 1, buttons: 1 });
  await firePointer(tiles[5]!, "pointermove", { shiftKey: true, pointerId: 1, buttons: 1 });
  await firePointer(window, "pointerup", { pointerId: 1, buttons: 0 });
  // Synthetic browser click after mouseup should be suppressed
  await fireMouseClick(tiles[5]!);

  expect(played).toEqual([]);
  expect(selectedNums()).toEqual(["2", "3", "4", "6"]);

  // Starting a drag then releasing mouse outside the window (next move/enter has buttons=0) ends drag without painting
  await firePointer(tiles[0]!, "pointerdown", { shiftKey: true, pointerId: 2, buttons: 1 });
  await firePointer(tiles[1]!, "pointermove", { shiftKey: true, pointerId: 2, buttons: 1 });
  expect(selectedNums()).toEqual(["1", "2"]);
  await firePointer(tiles[3]!, "pointermove", { shiftKey: true, pointerId: 2, buttons: 0 });
  await firePointer(tiles[6]!, "pointerenter", { pointerId: 2, buttons: 0 });
  expect(selectedNums()).toEqual(["1", "2"]);
});

test("Escape does not clear selection or swallow event when a menu, popover, or stacked dialog is open", async () => {
  const meta = sampleMeta(6);
  let menuEscapes = 0;
  const onMenuEscape = (e: KeyboardEvent) => {
    if (e.key === "Escape") menuEscapes++;
  };
  document.addEventListener("keydown", onMenuEscape);

  const overlay = document.createElement("div");
  overlay.setAttribute("role", "menu");
  const item = document.createElement("button");
  item.textContent = "Menu action";
  overlay.appendChild(item);

  try {
    await render(
      <EpisodeGrid meta={meta} episodes={meta.videos} progress={new Map()} onPlay={() => {}} />,
    );

    // Enter selection mode
    await fireMouseClick(tileEls()[0]!, { shiftKey: true });
    expect(selectedNums()).toEqual(["1"]);
    expect(document.querySelector(".dk-epg-dock")).not.toBeNull();

    // Open a stacked menu overlay; Escape must pass through to it without clearing selection
    document.body.appendChild(overlay);
    const ev = await press("Escape");
    expect(ev.defaultPrevented).toBe(false);
    expect(menuEscapes).toBe(1);
    expect(selectedNums()).toEqual(["1"]);
    expect(document.querySelector(".dk-epg-dock")).not.toBeNull();

    // Also verify Escape originating from inside a stacked dialog (.shud-dialog) is not swallowed
    overlay.remove();
    const hud = document.createElement("div");
    hud.className = "shud-dialog";
    const hudBtn = document.createElement("button");
    hud.appendChild(hudBtn);
    document.body.appendChild(hud);
    try {
      await act(async () => {
        hudBtn.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      });
      expect(menuEscapes).toBe(2);
      expect(selectedNums()).toEqual(["1"]);
    } finally {
      hud.remove();
    }

    // Once overlays are closed, Escape exits selection normally
    const exitEv = await press("Escape");
    expect(exitEv.defaultPrevented).toBe(true);
    expect(menuEscapes).toBe(2);
    expect(document.querySelector(".dk-epg-dock")).toBeNull();
  } finally {
    overlay.remove();
    document.removeEventListener("keydown", onMenuEscape);
  }
});

test("filtering out watched or filler tiles immediately prunes hidden episodes from selection so batch actions never hit invisible tiles", async () => {
  const meta = sampleMeta(6);
  const progress = new Map<string, Progress>([
    ["tt9990001:1:1", { metaId: meta.id, videoId: "tt9990001:1:1", type: "series", name: meta.name, position: 1440, duration: 1440, updatedAt: 1 }],
  ]);
  const savedBatches: Progress[][] = [];
  const restore = stubTauriInvoke((cmd, args) => {
    if (cmd === "progress_save_many") {
      savedBatches.push(args.progress);
      return null;
    }
    return [];
  });

  try {
    await render(
      <EpisodeGrid
        meta={meta}
        episodes={meta.videos}
        progress={progress}
        flagFor={(v) => (v.episode === 2 ? { filler: true, recap: false } : undefined)}
        onPlay={() => {}}
      />,
    );

    // Select Ep 1 (watched), Ep 2 (filler), Ep 3 (unwatched canon)
    await fireMouseClick(tileEls()[0]!, { shiftKey: true });
    await fireMouseClick(tileEls()[2]!, { shiftKey: true });
    expect(selectedNums()).toEqual(["1", "2", "3"]);
    expect(document.querySelector(".dk-epg-dock-count")?.textContent).toBe("3 selected");

    // Turn on Hide watched -> Ep 1 is pruned immediately
    await click(document.querySelector<HTMLButtonElement>("[aria-label='Hide watched episodes']")!);
    expect(selectedNums()).toEqual(["2", "3"]);
    expect(document.querySelector(".dk-epg-dock-count")?.textContent).toBe("2 selected");

    // Turn on Hide filler -> Ep 2 is pruned immediately, leaving only Ep 3
    await click(document.querySelector<HTMLButtonElement>("[aria-label='Hide filler episodes']")!);
    expect(selectedNums()).toEqual(["3"]);
    expect(document.querySelector(".dk-epg-dock-count")?.textContent).toBe("1 selected");

    // Batch Mark watched must ONLY send visible Ep 3, never hidden Ep 1 or Ep 2
    const watchBtn = [...document.querySelectorAll<HTMLButtonElement>(".dk-epg-act")].find((b) =>
      b.textContent?.includes("Mark watched"),
    )!;
    await click(watchBtn);
    await waitFor(() => savedBatches.length === 1);
    expect(savedBatches[0]!.map((r) => r.videoId)).toEqual(["tt9990001:1:3"]);
  } finally {
    restore();
  }
});

test("batch Mark watched / Mark unwatched invokes save_progress_many in one batch", async () => {
  const meta = sampleMeta(4);
  const savedBatches: unknown[][] = [];
  const restore = stubTauriInvoke((cmd, args) => {
    if (cmd === "progress_save_many") {
      savedBatches.push(args.progress);
      return null;
    }
    return [];
  });

  try {
    const progress = new Map<string, Progress>([
      ["tt9990001:1:1", { metaId: meta.id, videoId: "tt9990001:1:1", type: "series", name: meta.name, position: 1440, duration: 1440, updatedAt: 1 }],
    ]);

    const { rerender } = await render(
      <EpisodeGrid meta={meta} episodes={meta.videos} progress={progress} onPlay={() => {}} />,
    );

    // Select Ep 1 (watched) and Ep 2 (unwatched) -> button says "Mark watched"
    await fireMouseClick(tileEls()[0]!, { shiftKey: true });
    await fireMouseClick(tileEls()[1]!, { shiftKey: true });

    const watchBtn = [...document.querySelectorAll<HTMLButtonElement>(".dk-epg-act")].find((b) => b.textContent?.includes("Mark watched"))!;
    expect(watchBtn).toBeDefined();
    await click(watchBtn);

    await waitFor(() => savedBatches.length === 1);
    expect(savedBatches[0]!.length).toBe(2);
    expect((savedBatches[0]![1] as Progress).position).toBeGreaterThan(0);

    // Rerender with both watched -> button smartly switches to "Mark unwatched"
    const allWatched = new Map<string, Progress>([
      ["tt9990001:1:1", { metaId: meta.id, videoId: "tt9990001:1:1", type: "series", name: meta.name, position: 1440, duration: 1440, updatedAt: 1 }],
      ["tt9990001:1:2", { metaId: meta.id, videoId: "tt9990001:1:2", type: "series", name: meta.name, position: 1440, duration: 1440, updatedAt: 2 }],
    ]);
    await rerender(<EpisodeGrid meta={meta} episodes={meta.videos} progress={allWatched} onPlay={() => {}} />);

    const unwatchBtn = [...document.querySelectorAll<HTMLButtonElement>(".dk-epg-act")].find((b) => b.textContent?.includes("Mark unwatched"))!;
    expect(unwatchBtn).toBeDefined();
    await click(unwatchBtn);

    await waitFor(() => savedBatches.length === 2);
    expect((savedBatches[1]![0] as Progress).position).toBe(0);
    expect((savedBatches[1]![1] as Progress).position).toBe(0);
  } finally {
    restore();
  }
});

test("downloads integration shows downloaded dot, starts selection batch download, and removes selected downloads", async () => {
  const meta = sampleMeta(4);
  const downloads: Download[] = [
    {
      id: "tt9990001:1:1",
      metaId: meta.id,
      type: "series",
      name: meta.name,
      season: 1,
      episode: 1,
      quality: "1080p",
      file: "/tmp/ep1.mp4",
      received: 1000,
      total: 1000,
      state: "done",
      addedAt: 1,
    },
  ];
  const startedIds: string[] = [];
  const removedIds: string[] = [];

  const restore = stubTauriInvoke((cmd, args) => {
    if (cmd === "downloads_list") return [...downloads];
    if (cmd === "streams") {
      return {
        streams: [{ label: "1080p", stream: { url: "https://example.com/video.mp4" }, quality: { resolution: 1080 } }],
      };
    }
    if (cmd === "download_start") {
      startedIds.push(args.req.videoId);
      downloads.push({
        id: args.req.videoId,
        metaId: meta.id,
        type: "series",
        name: meta.name,
        season: args.req.season,
        episode: args.req.episode,
        quality: "1080p",
        file: `/tmp/${args.req.videoId}.mp4`,
        received: 1000,
        total: 1000,
        state: "done",
        addedAt: Date.now(),
      });
      return null;
    }
    if (cmd === "download_remove") {
      removedIds.push(args.id);
      const idx = downloads.findIndex((d) => d.id === args.id);
      if (idx >= 0) downloads.splice(idx, 1);
      return null;
    }
    return null;
  });

  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  try {
    await render(
      <QueryClientProvider client={qc}>
        <EpisodeGrid meta={meta} episodes={meta.videos} progress={new Map()} onPlay={() => {}} />
      </QueryClientProvider>,
    );

    await waitFor(() => tileEls()[0]!.hasAttribute("data-downloaded"));
    expect(tileEls()[0]!.querySelector(".dk-epg-dl-dot")).not.toBeNull();
    expect(tileEls()[1]!.querySelector(".dk-epg-dl-dot")).toBeNull();

    // Select Ep 1 (already downloaded) and Ep 2 (not downloaded)
    await fireMouseClick(tileEls()[0]!, { shiftKey: true });
    await fireMouseClick(tileEls()[1]!, { shiftKey: true });

    // Remove downloads button is visible because Ep 1 is downloaded
    const removeBtn = [...document.querySelectorAll<HTMLButtonElement>(".dk-epg-act")].find((b) => b.textContent?.includes("Remove downloads"))!;
    expect(removeBtn).toBeDefined();

    // Download button shows count of non-downloaded episodes (1)
    const dlBtn = [...document.querySelectorAll<HTMLButtonElement>(".dk-epg-act-primary")][0]!;
    expect(dlBtn.textContent).toContain("Download (1)");
    await click(dlBtn);

    await waitFor(() => startedIds.includes("tt9990001:1:2"));
    expect(startedIds).toEqual(["tt9990001:1:2"]);

    // Click Remove downloads for Ep 1
    await click(removeBtn);
    await waitFor(() => removedIds.includes("tt9990001:1:1"));
    expect(removedIds).toContain("tt9990001:1:1");
  } finally {
    cancelAllBatches();
    qc.clear();
    restore();
  }
});

test("VirtualizedTileGrid (>100 episodes) supports Shift+Click range selection smoothly", async () => {
  const episodes: Video[] = Array.from({ length: 120 }, (_, i) => ({
    id: `tt9990002:1:${i + 1}`,
    season: 1,
    episode: i + 1,
    title: `Chapter ${i + 1}`,
    released: "2020-01-01T00:00:00.000Z",
  }));
  const played: string[] = [];

  await render(
    <EpisodeGrid episodes={episodes} progress={new Map()} onPlay={(v) => played.push(v.id)} />,
  );

  expect(document.querySelector(".dk-epg-rows")).not.toBeNull();
  const tiles = tileEls();
  expect(tiles.length).toBeGreaterThan(10);

  await fireMouseClick(tiles[0]!, { shiftKey: true });
  await fireMouseClick(tiles[4]!, { shiftKey: true });

  expect(played).toEqual([]);
  expect(document.querySelector(".dk-epg-dock-count")?.textContent).toBe("5 selected");
});
