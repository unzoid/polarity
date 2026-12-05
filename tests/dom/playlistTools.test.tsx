import { afterAll, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import {
  createPlaylistOf,
  forgetPlaylists,
  setPlaylistSpace,
  usePlaylists,
} from "../../src/lib/library/playlists";
import { keys } from "../../src/lib/net/queryKeys";
import { RouterProvider, useRouter, type Route } from "../../src/lib/router";
import type { Meta, MetaPreview, Progress } from "../../src/lib/types";
import { LibraryPlaylist } from "../../src/screens/Library";
import { byText, click, render, tick, unmountRendered } from "./render";

const SPACE = "test-playlist-tools-dom";

async function resetSpace() {
  await unmountRendered();
  await act(async () => {
    forgetPlaylists(SPACE);
    setPlaylistSpace(SPACE);
  });
}

afterAll(async () => {
  await unmountRendered();
  forgetPlaylists(SPACE);
  setPlaylistSpace(null);
});

const films: MetaPreview[] = [
  { id: "tt0000101", type: "movie", name: "Zephyr Run", poster: "https://art.example/z.jpg" },
  { id: "tt0000102", type: "movie", name: "Alpha Drift", poster: "https://art.example/a.jpg" },
  { id: "tt0000103", type: "movie", name: "Harbour Nocturne", poster: "https://art.example/h.jpg" },
];

const metas: Record<string, Meta> = {
  tt0000101: { id: "tt0000101", type: "movie", name: "Zephyr Run", releaseInfo: "2018", runtime: "100 min", poster: "https://art.example/z.jpg" },
  tt0000102: { id: "tt0000102", type: "movie", name: "Alpha Drift", releaseInfo: "2024", runtime: "90 min", poster: "https://art.example/a.jpg" },
  tt0000103: { id: "tt0000103", type: "movie", name: "Harbour Nocturne", releaseInfo: "2010", runtime: "120 min", poster: "https://art.example/h.jpg" },
};

function Harness({ playlistId, onRoute }: { playlistId: string; onRoute?: (r: Route) => void }) {
  const { current } = useRouter();
  onRoute?.(current);
  const playlists = usePlaylists();
  return (
    <>
      <div data-testid="route-name">{current.name}</div>
      <div data-testid="route-id">{"id" in current ? String(current.id) : ""}</div>
      <div data-testid="stored-order">{playlists.find((p) => p.id === playlistId)?.items.map((i) => i.id).join(",")}</div>
      <LibraryPlaylist id={playlistId} fresh={false} />
    </>
  );
}

async function mountPlaylist(opts: {
  items?: MetaPreview[];
  history?: Progress[];
  seedMetas?: boolean;
}) {
  await resetSpace();
  const created = createPlaylistOf("Late Night Sci-Fi", opts.items ?? films)!;
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  qc.setQueryData(keys.history, opts.history ?? []);
  qc.setQueryData(keys.library, []);
  qc.setQueryData(keys.settings, { watchedThreshold: 92 });
  if (opts.seedMetas !== false) {
    for (const m of Object.values(metas)) qc.setQueryData(keys.meta(m.type, m.id), m);
  }
  let latestRoute: Route = { name: "playlist", id: created.id, fresh: false };
  const view = await render(
    <QueryClientProvider client={qc}>
      <RouterProvider initial={[{ name: "library" }, { name: "playlist", id: created.id, fresh: false }]}>
        <Harness playlistId={created.id} onRoute={(r) => { latestRoute = r; }} />
      </RouterProvider>
    </QueryClientProvider>,
  );
  await tick(20);
  return {
    ...view,
    playlistId: created.id,
    getRoute: () => latestRoute,
    cardTitles: () => [...view.container.querySelectorAll(".playlist-entry .card-title")].map((el) => el.textContent?.trim()),
    storedOrder: () => view.container.querySelector("[data-testid=stored-order]")?.textContent ?? "",
  };
}

test("renders completion progress bar + remaining runtime, and hides tools when empty", async () => {
  const history: Progress[] = [
    {
      metaId: "tt0000101",
      videoId: "tt0000101",
      type: "movie",
      name: "Zephyr Run",
      position: 5800,
      duration: 6000,
      updatedAt: 100,
    },
  ];
  const { container } = await mountPlaylist({ history });
  const metaText = container.querySelector(".playlist-progress-meta")?.textContent ?? "";
  expect(metaText).toContain("1 of 3 watched · 33%");
  // Unwatched: Alpha Drift (90m) + Harbour Nocturne (120m) = 210m = 3h 30m left
  expect(metaText).toContain("3h 30m left");

  const bar = container.querySelector<HTMLElement>("[role=progressbar]")!;
  expect(bar.getAttribute("aria-valuenow")).toBe("33");
  expect(bar.querySelector<HTMLElement>(".playlist-progress-fill")?.style.width).toBe("33%");

  // Empty playlist renders no progress bar or toolbar clutter
  const empty = await mountPlaylist({ items: [] });
  expect(empty.container.querySelector(".playlist-progress")).toBeNull();
  expect(empty.container.querySelector(".playlist-toolbar")).toBeNull();
});

test("switches sort order and persists via Apply order", async () => {
  const history: Progress[] = [
    {
      metaId: "tt0000101",
      videoId: "tt0000101",
      type: "movie",
      name: "Zephyr Run",
      position: 6000,
      duration: 6000,
      updatedAt: 100,
    },
  ];
  const { container, cardTitles, storedOrder } = await mountPlaylist({ history });
  expect(cardTitles()).toEqual(["Zephyr Run", "Alpha Drift", "Harbour Nocturne"]);
  expect(container.querySelector(".playlist-apply-order")).toBeNull();

  // Open sort dropdown and pick Title A-Z
  const trigger = container.querySelector<HTMLButtonElement>("[aria-label='Sort playlist']")!;
  await click(trigger);
  await tick(20);
  await click(byText(document.body, ".select-item", "Title A-Z"));
  await tick(20);

  expect(cardTitles()).toEqual(["Alpha Drift", "Harbour Nocturne", "Zephyr Run"]);
  // Reorder buttons hide while sorted; Apply order appears
  expect(container.querySelector(".playlist-reorder")).toBeNull();
  const applyBtn = byText(container, "button", "Apply order");
  await click(applyBtn);
  await tick(20);

  // Persisted to playlist store and returned to Custom mode
  expect(storedOrder()).toBe("tt0000102,tt0000103,tt0000101");
  expect(container.querySelector(".playlist-apply-order")).toBeNull();
  expect(container.querySelectorAll(".playlist-reorder").length).toBe(3);

  // Sort by Year (Newest): 2024 (Alpha Drift), 2018 (Zephyr Run), 2010 (Harbour Nocturne)
  await click(container.querySelector<HTMLButtonElement>("[aria-label='Sort playlist']")!);
  await tick(20);
  await click(byText(document.body, ".select-item", "Year (Newest)"));
  await tick(20);
  expect(cardTitles()).toEqual(["Alpha Drift", "Zephyr Run", "Harbour Nocturne"]);

  // Sort by Unwatched first: Alpha Drift & Harbour Nocturne before watched Zephyr Run
  await click(container.querySelector<HTMLButtonElement>("[aria-label='Sort playlist']")!);
  await tick(20);
  await click(byText(document.body, ".select-item", "Unwatched first"));
  await tick(20);
  expect(cardTitles()).toEqual(["Alpha Drift", "Harbour Nocturne", "Zephyr Run"]);
});

test("reorders items via Up/Down buttons and Alt+ArrowUp / Alt+ArrowDown keyboard shortcuts", async () => {
  const { container, cardTitles, storedOrder } = await mountPlaylist({});
  expect(cardTitles()).toEqual(["Zephyr Run", "Alpha Drift", "Harbour Nocturne"]);

  // First item's Up button is disabled; last item's Down button is disabled
  const firstUp = container.querySelector<HTMLButtonElement>("[aria-label='Move Zephyr Run up']")!;
  const lastDown = container.querySelector<HTMLButtonElement>("[aria-label='Move Harbour Nocturne down']")!;
  expect(firstUp.disabled).toBe(true);
  expect(lastDown.disabled).toBe(true);

  // Move Alpha Drift up via button
  await click(container.querySelector<HTMLButtonElement>("[aria-label='Move Alpha Drift up']")!);
  await tick(20);
  expect(cardTitles()).toEqual(["Alpha Drift", "Zephyr Run", "Harbour Nocturne"]);
  expect(storedOrder()).toBe("tt0000102,tt0000101,tt0000103");

  // Move Alpha Drift down via button
  await click(container.querySelector<HTMLButtonElement>("[aria-label='Move Alpha Drift down']")!);
  await tick(20);
  expect(cardTitles()).toEqual(["Zephyr Run", "Alpha Drift", "Harbour Nocturne"]);
  expect(storedOrder()).toBe("tt0000101,tt0000102,tt0000103");

  // Move Harbour Nocturne up via Alt+ArrowUp on its card
  const thirdCard = container.querySelector<HTMLElement>("[data-trash-key='tt0000103'] .card")!;
  await act(async () => {
    thirdCard.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", altKey: true, bubbles: true, cancelable: true }));
  });
  await tick(20);
  expect(cardTitles()).toEqual(["Zephyr Run", "Harbour Nocturne", "Alpha Drift"]);
  expect(storedOrder()).toBe("tt0000101,tt0000103,tt0000102");

  // Move Harbour Nocturne back down via Alt+ArrowDown
  const movedCard = container.querySelector<HTMLElement>("[data-trash-key='tt0000103'] .card")!;
  await act(async () => {
    movedCard.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true, cancelable: true }));
  });
  await tick(20);
  expect(cardTitles()).toEqual(["Zephyr Run", "Alpha Drift", "Harbour Nocturne"]);
});

test("Shuffle prefers unwatched titles and Play All navigates cleanly to title detail", async () => {
  // Mark 2 of 3 watched so Shuffle MUST pick the single remaining unwatched title (tt0000103)
  const history: Progress[] = [
    { metaId: "tt0000101", videoId: "tt0000101", type: "movie", name: "Zephyr Run", position: 6000, duration: 6000, updatedAt: 100 },
    { metaId: "tt0000102", videoId: "tt0000102", type: "movie", name: "Alpha Drift", position: 5400, duration: 5400, updatedAt: 101 },
  ];
  const { container, getRoute } = await mountPlaylist({ history });

  await click(byText(container, "button", "Shuffle"));
  await tick(20);
  expect(getRoute()).toMatchObject({ name: "detail", type: "movie", id: "tt0000103" });

  // Play All also picks the first unwatched item
  const view2 = await mountPlaylist({ history });
  await click(byText(view2.container, "button", "Play All"));
  await tick(20);
  expect(view2.getRoute()).toMatchObject({ name: "detail", type: "movie", id: "tt0000103" });
});

test("Copy Markdown copies checklist to clipboard with confirmation and Export JSON exports valid JSON", async () => {
  const history: Progress[] = [
    { metaId: "tt0000102", videoId: "tt0000102", type: "movie", name: "Alpha Drift", position: 5400, duration: 5400, updatedAt: 100 },
  ];
  const copied: string[] = [];
  const prevClipboard = Object.getOwnPropertyDescriptor(navigator, "clipboard");
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: {
      writeText: async (text: string) => {
        copied.push(text);
      },
    },
  });

  const createdBlobs: Blob[] = [];
  const prevCreateUrl = URL.createObjectURL;
  const prevRevokeUrl = URL.revokeObjectURL;
  URL.createObjectURL = ((blob: Blob) => {
    createdBlobs.push(blob);
    return "blob:test-playlist";
  }) as typeof URL.createObjectURL;
  URL.revokeObjectURL = (() => {}) as typeof URL.revokeObjectURL;

  try {
    const { container } = await mountPlaylist({ history });
    const copyBtn = byText(container, "button", "Copy Markdown");
    await click(copyBtn);
    await tick(20);

    expect(copied).toEqual([
      "# Late Night Sci-Fi\n\n- [ ] Zephyr Run (2018)\n- [x] Alpha Drift (2024)\n- [ ] Harbour Nocturne (2010)",
    ]);
    expect(copyBtn.textContent?.trim()).toBe("Copied");

    const exportBtn = byText(container, "button", "Export JSON");
    await click(exportBtn);
    await tick(20);

    expect(createdBlobs).toHaveLength(1);
    const jsonText = await createdBlobs[0].text();
    const parsed = JSON.parse(jsonText);
    expect(parsed.version).toBe(1);
    expect(parsed.name).toBe("Late Night Sci-Fi");
    expect(parsed.items.map((i: { id: string }) => i.id)).toEqual(["tt0000101", "tt0000102", "tt0000103"]);
    expect(exportBtn.textContent?.trim()).toBe("Exported");

    // When clipboard is unavailable, Copy Markdown falls back to downloading a .md file
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined });
    await click(copyBtn);
    await tick(20);
    expect(createdBlobs).toHaveLength(2);
    expect(await createdBlobs[1].text()).toBe(
      "# Late Night Sci-Fi\n\n- [ ] Zephyr Run (2018)\n- [x] Alpha Drift (2024)\n- [ ] Harbour Nocturne (2010)",
    );
    expect(copyBtn.textContent?.trim()).toBe("Saved .md");
  } finally {
    if (prevClipboard) Object.defineProperty(navigator, "clipboard", prevClipboard);
    else delete (navigator as { clipboard?: unknown }).clipboard;
    URL.createObjectURL = prevCreateUrl;
    URL.revokeObjectURL = prevRevokeUrl;
  }
});
