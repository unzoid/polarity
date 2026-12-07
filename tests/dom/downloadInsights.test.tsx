import { afterAll, afterEach, describe, expect, test } from "bun:test";
import { DeskDownloads } from "../../src/desk/DeskDownloads";
import type { Download } from "../../src/lib/library";
import { setRemoveDelayForTests } from "../../src/lib/library/downloads";
import { DOWNLOAD_SORT_STORAGE_KEY } from "../../src/lib/library/downloadInsights";
import { keys, queryClient } from "../../src/lib/net";
import type { Progress } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { byText, click, stubTauriInvoke, waitFor } from "./render";

const GB = 1_000_000_000;

const makeDownload = (over: Partial<Download> & { id: string; metaId: string; name: string }): Download => ({
  type: "series",
  quality: "1080p",
  file: `/downloads/${over.id}.mkv`,
  received: over.total ?? 1 * GB,
  total: 1 * GB,
  state: "done",
  addedAt: 1000,
  ...over,
});

const invokes: Array<{ cmd: string; args?: Record<string, unknown> }> = [];
let mockDownloads: Download[] = [];
let mockProgress: Progress[] = [];

const restoreInvoke = stubTauriInvoke(async (cmd: string, args?: Record<string, unknown>) => {
  invokes.push({ cmd, args });
  if (cmd === "downloads_list") return mockDownloads;
  if (cmd === "downloads_storage") return { dir: "/downloads", free: 48 * GB, custom: false };
  if (cmd === "progress_for") return mockProgress.filter((p) => p.metaId === args?.metaId);
  return null;
});

const restoreRemoveDelay = setRemoveDelayForTests(0);
afterAll(() => {
  restoreRemoveDelay();
  restoreInvoke();
});
afterEach(() => {
  invokes.length = 0;
  mockDownloads = [];
  mockProgress = [];
  queryClient.clear();
});

async function mountDownloads(downloads: Download[], progress: Progress[] = []) {
  mockDownloads = downloads;
  mockProgress = progress;
  const metaIds = [...new Set(downloads.map((d) => d.metaId))];
  const seed: Array<[readonly unknown[], unknown]> = [
    [["downloads"], downloads],
    [["downloads", "storage"], { dir: "/downloads", free: 48 * GB, custom: false }],
    ...metaIds.map((metaId): [readonly unknown[], unknown] => [
      keys.progress(metaId),
      progress.filter((p) => p.metaId === metaId),
    ]),
  ];
  return renderWithQuery(<DeskDownloads onBack={() => {}} chrome="nav" />, {
    qc: queryClient,
    seed,
    router: true,
    account: "signed-out",
  });
}

describe("DeskDownloads insights & bulk queue controls", () => {
  test("renders segmented storage bar, folds >5 titles into Other, and expands/scrolls target title on legend click", async () => {
    const downloads: Download[] = [
      makeDownload({ id: "s1:1:1", metaId: "s1", name: "Blue Hour", season: 1, episode: 1, episodeTitle: "Pilot", total: 3 * GB, addedAt: 100 }),
      makeDownload({ id: "s1:1:2", metaId: "s1", name: "Blue Hour", season: 1, episode: 2, episodeTitle: "Tide", total: 2 * GB, addedAt: 110 }),
      makeDownload({ id: "m1", metaId: "m1", name: "Northbound", type: "movie", total: 4 * GB, addedAt: 200 }),
      makeDownload({ id: "m2", metaId: "m2", name: "Amber Hours", type: "movie", total: 3 * GB, addedAt: 300 }),
      makeDownload({ id: "m3", metaId: "m3", name: "Copper Sky", type: "movie", total: 2 * GB, addedAt: 400 }),
      makeDownload({ id: "m4", metaId: "m4", name: "Driftwood", type: "movie", total: 1.5 * GB, addedAt: 500 }),
      makeDownload({ id: "m5", metaId: "m5", name: "Lowlands", type: "movie", total: 1 * GB, addedAt: 600 }),
    ];

    const { container } = await mountDownloads(downloads);

    const bar = container.querySelector(".dk-dl-storage");
    expect(bar).not.toBeNull();
    const segments = [...container.querySelectorAll(".dk-dl-storage-seg")];
    expect(segments).toHaveLength(6);
    expect(segments[0].getAttribute("data-key")).toBe("s1");
    expect(segments[5].hasAttribute("data-other")).toBe(true);

    const legendPills = [...container.querySelectorAll(".dk-dl-legend-pill")];
    expect(legendPills).toHaveLength(6);
    expect(legendPills[0].textContent).toContain("Blue Hour");
    expect(legendPills[0].textContent).toContain("5.0 GB");
    expect(legendPills[5].textContent).toContain("Other (1)");
    expect(legendPills[5].textContent).toContain("1.0 GB");

    // Clicking the collapsed series legend pill expands it, focuses it, and calls scrollIntoView.
    const showGroup = container.querySelector<HTMLElement>('section.dk-dl-group[data-title-key="s1"]')!;
    expect(showGroup.hasAttribute("data-open")).toBe(false);
    let scrolled = false;
    showGroup.scrollIntoView = () => {
      scrolled = true;
    };

    await click(legendPills[0]);
    expect(showGroup.hasAttribute("data-open")).toBe(true);
    expect(showGroup.hasAttribute("data-focused")).toBe(true);
    expect(scrolled).toBe(true);
    expect(showGroup.textContent).toContain("Pilot");

    // Clicking the focused legend pill again toggles focus off.
    await click(legendPills[0]);
    expect(showGroup.hasAttribute("data-focused")).toBe(false);
  });

  test("hides storage breakdown bar when there are no completed titles with bytes", async () => {
    const downloads: Download[] = [
      makeDownload({ id: "a1", metaId: "a1", name: "Active Only", type: "movie", state: "downloading", received: 0.5 * GB, total: 2 * GB }),
    ];
    const { container } = await mountDownloads(downloads);
    expect(container.querySelector(".dk-dl-storage")).toBeNull();
  });

  test("excludes in-progress downloads from storage breakdown so every segment targets a completed title", async () => {
    const downloads: Download[] = [
      makeDownload({ id: "m1", metaId: "m1", name: "Completed Film", type: "movie", state: "done", total: 2 * GB, addedAt: 200 }),
      makeDownload({ id: "m2", metaId: "m2", name: "Second Film", type: "movie", state: "done", total: 1 * GB, addedAt: 100 }),
      makeDownload({ id: "a1", metaId: "a1", name: "Still Downloading", type: "movie", state: "downloading", received: 1 * GB, total: 4 * GB, addedAt: 300 }),
    ];
    const { container } = await mountDownloads(downloads);
    const segments = [...container.querySelectorAll(".dk-dl-storage-seg")];
    expect(segments.map((s) => s.getAttribute("data-key"))).toEqual(["m1", "m2"]);
    expect(container.querySelector(".dk-dl-storage")?.textContent).not.toContain("Still Downloading");
  });

  test("switches sort order between Recent, Largest, and A-Z and persists to localStorage", async () => {
    const downloads: Download[] = [
      makeDownload({ id: "m1", metaId: "m1", name: "Zeta", type: "movie", total: 2.5 * GB, addedAt: 300 }),
      makeDownload({ id: "m2", metaId: "m2", name: "Alpha", type: "movie", total: 1.5 * GB, addedAt: 100 }),
      makeDownload({ id: "m3", metaId: "m3", name: "Middle", type: "movie", total: 4.5 * GB, addedAt: 200 }),
    ];

    const { container } = await mountDownloads(downloads);
    const groupOrder = () => [...container.querySelectorAll<HTMLElement>(".dk-dl-list > .dk-dl-group")].map((el) => el.dataset.titleKey);

    // Default: Recent (300, 200, 100)
    expect(groupOrder()).toEqual(["m1", "m3", "m2"]);

    // Switch to Largest (4.5 GB, 2.5 GB, 1.5 GB)
    await click(byText(container, ".dk-dl-sort-btn", "Largest"));
    expect(groupOrder()).toEqual(["m3", "m1", "m2"]);
    expect(localStorage.getItem(DOWNLOAD_SORT_STORAGE_KEY)).toBe("largest");

    // Switch to A-Z (Alpha, Middle, Zeta)
    await click(byText(container, ".dk-dl-sort-btn", "A-Z"));
    expect(groupOrder()).toEqual(["m2", "m3", "m1"]);
    expect(localStorage.getItem(DOWNLOAD_SORT_STORAGE_KEY)).toBe("alpha");

    // Switch back to Recent
    await click(byText(container, ".dk-dl-sort-btn", "Recent"));
    expect(groupOrder()).toEqual(["m1", "m3", "m2"]);
    expect(localStorage.getItem(DOWNLOAD_SORT_STORAGE_KEY)).toBe("recent");
  });

  test("shows exact reclaimable watched bytes before clicking and arms confirmation with Free X GB", async () => {
    const downloads: Download[] = [
      makeDownload({ id: "s1:1:1", metaId: "s1", name: "Harbor Watch", season: 1, episode: 1, total: 1.4 * GB }),
      makeDownload({ id: "s1:1:2", metaId: "s1", name: "Harbor Watch", season: 1, episode: 2, total: 2.4 * GB }),
      makeDownload({ id: "s1:1:3", metaId: "s1", name: "Harbor Watch", season: 1, episode: 3, total: 1.0 * GB }),
    ];
    const progress: Progress[] = [
      { metaId: "s1", videoId: "s1:1:1", type: "series", name: "Harbor Watch", season: 1, episode: 1, position: 2900, duration: 3000, updatedAt: 500 },
      { metaId: "s1", videoId: "s1:1:2", type: "series", name: "Harbor Watch", season: 1, episode: 2, position: 2950, duration: 3000, updatedAt: 600 },
    ];

    const { container } = await mountDownloads(downloads, progress);
    const getReclaimBtn = () => container.querySelector<HTMLButtonElement>(".dk-dl-reclaim")!;
    expect(getReclaimBtn()).not.toBeNull();
    expect(getReclaimBtn().textContent).toBe("Clear watched (2 · 3.8 GB)");

    // First click arms 2-click confirmation with exact reclaim space preview
    await click(getReclaimBtn());
    expect(getReclaimBtn().hasAttribute("data-armed")).toBe(true);
    expect(getReclaimBtn().textContent).toBe("Free 3.8 GB");

    // Second click removes only the 2 watched episodes
    await click(getReclaimBtn());
    await waitFor(() => invokes.filter((i) => i.cmd === "download_remove").length === 2);
    const removedIds = invokes.filter((i) => i.cmd === "download_remove").map((i) => i.args?.id);
    expect(removedIds).toEqual(["s1:1:1", "s1:1:2"]);
  });

  test("invokes Pause all, Resume all, and Retry failed bulk actions on the matching active downloads", async () => {
    const downloads: Download[] = [
      makeDownload({ id: "dl-1", metaId: "m1", name: "Downloading One", type: "movie", state: "downloading", received: 0.5 * GB, total: 2 * GB }),
      makeDownload({ id: "dl-2", metaId: "m2", name: "Downloading Two", type: "movie", state: "downloading", received: 1.0 * GB, total: 2 * GB }),
      makeDownload({ id: "ps-1", metaId: "m3", name: "Paused One", type: "movie", state: "paused", received: 0.3 * GB, total: 1.3 * GB }),
      makeDownload({ id: "fl-1", metaId: "m4", name: "Failed One", type: "movie", state: "failed", received: 0, total: 1.5 * GB, error: "Link expired" }),
      makeDownload({ id: "fl-2", metaId: "m5", name: "Failed Two", type: "movie", state: "failed", received: 0, total: 1.0 * GB, error: "Timeout" }),
    ];

    const { container } = await mountDownloads(downloads);

    const remaining = container.querySelector(".dk-dl-remaining");
    expect(remaining?.textContent).toBe("6.0 GB left");

    const pauseAllBtn = byText(container, ".dk-dl-queue-btn", "Pause all");
    const resumeAllBtn = byText(container, ".dk-dl-queue-btn", "Resume all");
    const retryFailedBtn = byText(container, ".dk-dl-queue-btn", "Retry failed (2)");

    await click(pauseAllBtn);
    await waitFor(() => invokes.filter((i) => i.cmd === "download_pause").length === 2);
    expect(invokes.filter((i) => i.cmd === "download_pause").map((i) => i.args?.id)).toEqual(["dl-1", "dl-2"]);

    invokes.length = 0;
    await click(resumeAllBtn);
    await waitFor(() => invokes.filter((i) => i.cmd === "download_resume").length === 1);
    expect(invokes.filter((i) => i.cmd === "download_resume").map((i) => i.args?.id)).toEqual(["ps-1"]);

    invokes.length = 0;
    await click(retryFailedBtn);
    await waitFor(() => invokes.filter((i) => i.cmd === "download_resume").length === 2);
    expect(invokes.filter((i) => i.cmd === "download_resume").map((i) => i.args?.id)).toEqual(["fl-1", "fl-2"]);
  });
});
