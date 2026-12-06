import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { act } from "react";
import { DeskMy } from "../../src/desk/DeskMy";
import { WatchStatsSheet } from "../../src/desk/WatchStatsSheet";
import type { Download } from "../../src/lib/library/downloads";
import { computeWatchStats, type TopShow } from "../../src/lib/library/watchStats";
import { keys } from "../../src/lib/net/queryKeys";
import { useRouter, type Route } from "../../src/lib/router";
import type { LibraryItem, Progress } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { click, press, stubTauriInvoke, tick } from "./render";

let restoreTauri: (() => void) | undefined;

beforeEach(() => {
  restoreTauri = stubTauriInvoke((cmd) => {
    if (cmd === "downloads_list") return [];
    if (cmd === "watch_history") return [];
    if (cmd === "continue_watching") return [];
    if (cmd === "library_list") return [];
    return null;
  });
});

afterEach(() => {
  restoreTauri?.();
  restoreTauri = undefined;
});

function RouteProbe({ onRoute }: { onRoute: (r: Route) => void }) {
  const { current } = useRouter();
  onRoute(current);
  return null;
}

const now = Date.now();
const day = 86_400_000;

const sampleHistory: Progress[] = [
  {
    metaId: "tt9100001",
    videoId: "tt9100001",
    type: "movie",
    name: "The Glass Orchard",
    position: 7200,
    duration: 7200,
    updatedAt: now - 2 * 3_600_000,
  },
  {
    metaId: "tt9200001",
    videoId: "tt9200001:1:1",
    type: "series",
    name: "Low Water Station",
    poster: "https://art.example/low-water.jpg",
    season: 1,
    episode: 1,
    position: 3600,
    duration: 3600,
    updatedAt: now - day,
  },
  {
    metaId: "tt9200002",
    videoId: "tt9200002:1:1",
    type: "series",
    name: "Blue Hour",
    season: 1,
    episode: 1,
    position: 3000,
    duration: 3000,
    updatedAt: now - 4 * day,
  },
];

const sampleWatching: Progress[] = [
  {
    metaId: "tt9200001",
    videoId: "tt9200001:1:2",
    type: "series",
    name: "Low Water Station",
    poster: "https://art.example/low-water.jpg",
    season: 1,
    episode: 2,
    position: 1800,
    duration: 3600,
    updatedAt: now - 30 * 60_000,
  },
];

const sampleSaved: LibraryItem[] = [
  { id: "tt9100001", type: "movie", name: "The Glass Orchard", addedAt: now - 10 * day },
  { id: "tt9100002", type: "movie", name: "Northbound", addedAt: now - 8 * day },
  { id: "tt9100003", type: "movie", name: "Paper Lanterns", addedAt: now - 6 * day },
];

const sampleDownloads: Download[] = [
  {
    id: "tt9100001",
    metaId: "tt9100001",
    type: "movie",
    name: "The Glass Orchard",
    quality: "1080p",
    file: "/downloads/tt9100001.mkv",
    received: 2_400_000_000,
    total: 2_400_000_000,
    state: "done",
    addedAt: now - day,
  },
];

describe("DeskMy Watch Insights", () => {
  test("hides the watch insights summary strip when watch history and watching are empty", async () => {
    const { container } = await renderWithQuery(<DeskMy chrome="nav" />, {
      account: "signed-out",
      router: true,
      seed: [
        [keys.history, []],
        [keys.continue, []],
        [keys.library, sampleSaved],
        [["downloads"], sampleDownloads],
      ],
    });

    expect(container.querySelector(".dk-ws-strip")).toBeNull();
    expect(document.querySelector(".dk-ws-layer")).toBeNull();
  });

  test("renders summary strip, opens insights modal with metrics & 84-day heatmap, navigates to top show, and dismisses on Escape", async () => {
    let latestRoute: Route | null = null;

    const { container } = await renderWithQuery(
      <>
        <DeskMy chrome="nav" />
        <RouteProbe onRoute={(r) => { latestRoute = r; }} />
      </>,
      {
        account: "signed-out",
        router: true,
        seed: [
          [keys.history, sampleHistory],
          [keys.continue, sampleWatching],
          [keys.library, sampleSaved],
          [["downloads"], sampleDownloads],
        ],
      },
    );

    const strip = container.querySelector<HTMLButtonElement>(".dk-ws-strip");
    expect(strip).not.toBeNull();
    // Before opening the sheet, series only have latest-per-title history, so the strip shows truthful title-level wording.
    expect(strip!.textContent).toContain("3 titles watched");
    expect(strip!.textContent).toContain("1 movie");
    expect(strip!.textContent).toContain("2 shows");
    expect(strip!.textContent).not.toContain("2 episodes");
    expect(strip!.textContent).toContain("View Insights");

    // Open WatchStatsSheet (falls back gracefully to history + watching when progress_for returns null/empty)
    await click(strip);
    const dialog = document.querySelector<HTMLElement>(".dk-ws-layer");
    expect(dialog).not.toBeNull();
    expect(dialog!.getAttribute("role")).toBe("dialog");
    expect(dialog!.getAttribute("aria-modal")).toBe("true");
    expect(dialog!.textContent).toContain("Watch Insights");
    expect(dialog!.textContent).toContain("4h 20m");
    expect(dialog!.textContent).toContain("3 on My List, 2 not started.");
    expect(dialog!.textContent).toContain("Offline library");
    expect(dialog!.textContent).toContain("2.4 GB");

    // 84 daily bars; hovering an active day swaps the streak readout for that day's detail
    const cells = [...dialog!.querySelectorAll<HTMLElement>(".dk-ws-cell")];
    expect(cells).toHaveLength(84);
    const activeCells = cells.filter((c) => c.dataset.active !== undefined);
    expect(activeCells.length).toBeGreaterThanOrEqual(3);
    const readout = dialog!.querySelector<HTMLElement>(".dk-ws-readout")!;
    expect(readout.textContent).toContain("of the last 30 days");
    await act(async () => void activeCells[0].firstElementChild!.dispatchEvent(new MouseEvent("pointerover", { bubbles: true })));
    expect(readout.textContent).toContain("item");

    // Movie vs series split in the lead sentence (7200 vs 8400 => 46% vs 54%)
    expect(dialog!.textContent).toContain("46% movies and 54% series");

    // Top Watched Shows: Low Water Station (1 ep + 5400s) beats Blue Hour (1 ep + 3000s)
    const showButtons = [...dialog!.querySelectorAll<HTMLButtonElement>(".dk-ws-show")];
    expect(showButtons).toHaveLength(2);
    expect(showButtons[0].textContent).toContain("Low Water Station");
    expect(showButtons[0].textContent).toContain("1 episode");
    expect(showButtons[0].textContent).toContain("1h 30m");
    expect(showButtons[1].textContent).toContain("Blue Hour");

    // Dismiss via Escape
    await press("Escape", dialog!);
    expect(document.querySelector(".dk-ws-layer")).toBeNull();

    // Reopen and dismiss via scrim click
    await click(strip);
    const scrim = document.querySelector<HTMLElement>(".dk-ws-scrim");
    expect(scrim).not.toBeNull();
    await click(scrim);
    expect(document.querySelector(".dk-ws-layer")).toBeNull();

    // Reopen and click Top Watched Show -> navigates to detail and closes modal
    await click(strip);
    const firstShow = document.querySelector<HTMLButtonElement>(".dk-ws-show");
    expect(firstShow).not.toBeNull();
    await click(firstShow);
    expect(document.querySelector(".dk-ws-layer")).toBeNull();
    expect(latestRoute).toMatchObject({
      name: "detail",
      type: "series",
      id: "tt9200001",
      preview: { id: "tt9200001", type: "series", name: "Low Water Station" },
    });
  });

  test("WatchStatsSheet renders multi-episode ranking and fires onOpenShow / onClose cleanly", async () => {
    const stats = computeWatchStats({
      history: [
        ...Array.from({ length: 4 }, (_, i) => ({
          metaId: "tt9200010",
          videoId: `tt9200010:1:${i + 1}`,
          type: "series" as const,
          name: "Kingsbridge",
          position: 3000,
          duration: 3000,
          updatedAt: now - (i + 1) * day,
        })),
      ],
      now,
    });
    let opened: TopShow | null = null;
    let closed = 0;

    await renderWithQuery(
      <WatchStatsSheet
        open
        stats={stats}
        profileName="Alex"
        onClose={() => { closed += 1; }}
        onOpenShow={(show) => { opened = show; }}
      />,
    );

    const dialog = document.querySelector<HTMLElement>(".dk-ws-layer");
    expect(dialog).not.toBeNull();
    expect(dialog!.textContent).toContain("Alex · On this device");
    expect(dialog!.textContent).toContain("Kingsbridge");
    expect(dialog!.textContent).toContain("4 episodes");

    await click(dialog!.querySelector(".dk-ws-show"));
    expect(opened).toMatchObject({ metaId: "tt9200010", name: "Kingsbridge", episodes: 4 });

    await click(dialog!.querySelector(".dk-ws-close"));
    expect(closed).toBe(1);
  });

  test("WatchStatsSheet fetches per-episode progress via progress_for for every series when opened", async () => {
    const requestedMetaIds: string[] = [];
    restoreTauri?.();
    restoreTauri = stubTauriInvoke((cmd, args) => {
      if (cmd === "downloads_list") return [];
      if (cmd === "watch_history") return sampleHistory;
      if (cmd === "continue_watching") return sampleWatching;
      if (cmd === "library_list") return sampleSaved;
      if (cmd === "progress_for") {
        const metaId = String(args?.metaId ?? "");
        requestedMetaIds.push(metaId);
        if (metaId === "tt9200001") {
          return [
            { metaId: "tt9200001", videoId: "tt9200001:1:1", type: "series", name: "Low Water Station", poster: "https://art.example/low-water.jpg", season: 1, episode: 1, position: 3600, duration: 3600, updatedAt: now - 3 * day },
            { metaId: "tt9200001", videoId: "tt9200001:1:2", type: "series", name: "Low Water Station", poster: "https://art.example/low-water.jpg", season: 1, episode: 2, position: 3600, duration: 3600, updatedAt: now - 2 * day },
            { metaId: "tt9200001", videoId: "tt9200001:1:3", type: "series", name: "Low Water Station", poster: "https://art.example/low-water.jpg", season: 1, episode: 3, position: 3600, duration: 3600, updatedAt: now - day },
          ];
        }
        if (metaId === "tt9200002") {
          return [
            { metaId: "tt9200002", videoId: "tt9200002:1:1", type: "series", name: "Blue Hour", season: 1, episode: 1, position: 3000, duration: 3000, updatedAt: now - 4 * day },
            { metaId: "tt9200002", videoId: "tt9200002:1:2", type: "series", name: "Blue Hour", season: 1, episode: 2, position: 3000, duration: 3000, updatedAt: now - 3 * day },
          ];
        }
        return [];
      }
      return null;
    });

    const { container } = await renderWithQuery(<DeskMy chrome="nav" />, {
      account: "signed-out",
      router: true,
      seed: [
        [keys.history, sampleHistory],
        [keys.continue, []],
        [keys.library, sampleSaved],
        [["downloads"], sampleDownloads],
      ],
    });

    // Does not query progress_for until WatchStatsSheet is actually opened.
    expect(requestedMetaIds).toEqual([]);

    await click(container.querySelector<HTMLButtonElement>(".dk-ws-strip")!);
    await tick(30);

    expect(requestedMetaIds.sort()).toEqual(["tt9200001", "tt9200002"]);

    const dialog = document.querySelector<HTMLElement>(".dk-ws-layer")!;
    expect(dialog).not.toBeNull();
    // Movie (7200s) + Low Water Station (3 × 3600s = 10800s) + Blue Hour (2 × 3000s = 6000s) = 24000s = 6h 40m
    expect(dialog.textContent).toContain("6h 40m");
    // 5 completed episodes across 2 shows
    const showButtons = [...dialog.querySelectorAll<HTMLButtonElement>(".dk-ws-show")];
    expect(showButtons[0].textContent).toContain("Low Water Station");
    expect(showButtons[0].textContent).toContain("3 episodes");
    expect(showButtons[0].textContent).toContain("3h");
    expect(showButtons[1].textContent).toContain("Blue Hour");
    expect(showButtons[1].textContent).toContain("2 episodes");
    expect(showButtons[1].textContent).toContain("1h 40m");
  });
});
