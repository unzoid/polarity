import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { act } from "react";
import { DeskMy } from "../../src/desk/DeskMy";
import { WatchStatsSheet } from "../../src/desk/WatchStatsSheet";
import type { Download } from "../../src/lib/library/downloads";
import type { InsightsTitle } from "../../src/desk/WatchStatsSheet";
import { computeWatchStats } from "../../src/lib/library/watchStats";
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
    updatedAt: now - 2 * day,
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

  test("renders summary strip, opens insights with the total, 12 weeks and findings, navigates to a show, and dismisses on Escape", async () => {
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
    expect(dialog!.textContent).toContain("You haven't started 2 of the 3 titles on My List");
    expect(dialog!.textContent).toContain("Offline library");
    expect(dialog!.textContent).toContain("2.4 GB");

    // 12 weekly bars; hovering one swaps the last-7-days readout for that week
    const weeks = [...dialog!.querySelectorAll<HTMLElement>(".dk-ws-week")];
    expect(weeks).toHaveLength(12);
    expect(weeks[11].dataset.on).toBeDefined();
    const readout = dialog!.querySelector<HTMLElement>(".dk-ws-trend .dk-ws-readout")!;
    expect(readout.textContent).toContain("in the last 7 days");
    await act(async () => void weeks[5].firstElementChild!.dispatchEvent(new MouseEvent("pointerover", { bubbles: true })));
    expect(readout.textContent).toContain("Nothing watched");

    // Shows carry their share of the time (series 8400s of 15600s => 54%)
    expect(dialog!.textContent).toContain("54% of your time");

    // Shows by time: Low Water Station (2 episodes, 5400s) beats Blue Hour (1 episode, 3000s)
    const showButtons = [...dialog!.querySelectorAll<HTMLButtonElement>(".dk-ws-show")];
    expect(showButtons).toHaveLength(2);
    expect(showButtons[0].textContent).toContain("Low Water Station");
    expect(showButtons[0].textContent).toContain("S1 E2 · 2 episodes");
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

  test("WatchStatsSheet renders multi-episode ranking and fires onOpenTitle / onClose cleanly", async () => {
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
    let opened: InsightsTitle | null = null;
    let closed = 0;

    await renderWithQuery(
      <WatchStatsSheet
        open
        stats={stats}
        profileName="Alex"
        onClose={() => { closed += 1; }}
        onOpenTitle={(title) => { opened = title; }}
      />,
    );

    const dialog = document.querySelector<HTMLElement>(".dk-ws-layer");
    expect(dialog).not.toBeNull();
    expect(dialog!.textContent).toContain("Alex · On this device");
    expect(dialog!.textContent).toContain("Kingsbridge");
    expect(dialog!.textContent).toContain("4 episodes");

    await click(dialog!.querySelector(".dk-ws-show"));
    expect(opened).toMatchObject({ id: "tt9200010", type: "series", name: "Kingsbridge" });

    await click(dialog!.querySelector(".dk-ws-close"));
    expect(closed).toBe(1);
  });

  test("WatchStatsSheet leads each section with what the history says, and opens a waiting title", async () => {
    const base = new Date(now);
    // Stopped at 11:30pm, `back` days ago.
    const night = (back: number) => new Date(base.getFullYear(), base.getMonth(), base.getDate() - back, 23, 30).getTime();
    const episode = (metaId: string, name: string, e: number, back: number): Progress => ({
      metaId, videoId: `${metaId}:1:${e}`, type: "series", name, season: 1, episode: e, position: 1500, duration: 1500, updatedAt: night(back),
    });
    const movie = (metaId: string, name: string, position: number, back: number): Progress => ({
      metaId, videoId: metaId, type: "movie", name, position, duration: 6000, updatedAt: night(back),
    });
    const stats = computeWatchStats({
      history: [
        episode("kept", "Harbor Lights", 1, 9), episode("kept", "Harbor Lights", 2, 9), episode("kept", "Harbor Lights", 3, 9), episode("kept", "Harbor Lights", 4, 8),
        ...["Pilot A", "Pilot B", "Pilot C", "Pilot D", "Pilot E"].map((name, i) => episode(`p${i}`, name, 1, 10 + i)),
        movie("m1", "The Long Field", 6000, 3),
        movie("m2", "Cold Open", 1800, 20), movie("m3", "Paper Moon Run", 1800, 30), movie("m4", "North Shore", 1800, 40),
      ],
      saved: [
        { id: "w1", type: "movie", name: "Saltwater", addedAt: now - 100 * day },
        { id: "w2", type: "series", name: "Glasshouse", addedAt: now - 3 * day },
      ],
      now,
    });
    let opened: InsightsTitle | null = null;
    await renderWithQuery(<WatchStatsSheet open stats={stats} onClose={() => {}} onOpenTitle={(t) => { opened = t; }} />);
    const text = document.querySelector(".dk-ws-layer")!.textContent!;

    expect(text).toContain("100% of your watching is after 9pm");
    expect(document.querySelectorAll(".dk-ws-rc")).toHaveLength(7 * 24);

    expect(text).toContain("1 of the 6 shows you started went past the first episode");
    expect(text).toContain("You watched 3 episodes of Harbor Lights on");

    expect(text).toContain("You finished 1 of 4 movies");
    expect(text).toContain("3 stopped partway, at a median of 30m");
    expect(document.querySelectorAll(".dk-ws-stop")).toHaveLength(4);

    expect(text).toContain("You haven't started any of the 2 titles on My List");
    expect(text).toContain("The oldest, Saltwater, was added in");
    const waiting = [...document.querySelectorAll<HTMLButtonElement>(".dk-ws-wait")];
    expect(waiting.map((b) => b.getAttribute("aria-label"))).toEqual(["Saltwater, on My List for 3 months", "Glasshouse, on My List for 3 days"]);
    await click(waiting[0]);
    expect(opened).toMatchObject({ id: "w1", type: "movie", name: "Saltwater" });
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
