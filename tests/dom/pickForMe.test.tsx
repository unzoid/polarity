import { afterEach, describe, expect, test } from "bun:test";
import { act } from "react";
import { PickForMeDialog } from "../../src/desk/PickForMeDialog";
import { createPlaylistOf, deletePlaylists, usePlaylists } from "../../src/lib/library";
import { closePickForMe, isPickForMeOpen, openPickForMe } from "../../src/lib/library/picker";
import { keys } from "../../src/lib/net";
import { useRouter, type Route } from "../../src/lib/router";
import type { LibraryItem, Meta, Progress } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { byText, click, press, unmountRendered } from "./render";

// Made-up titles & art URLs (per AGENTS.md).
const SAVED: LibraryItem[] = [
  { id: "tt0000101", type: "movie", name: "Harbour Lights", poster: "https://image.tmdb.org/t/p/original/harbour.jpg", addedAt: 400 },
  { id: "tt0000102", type: "movie", name: "Glass Meridian", poster: "https://image.tmdb.org/t/p/original/meridian.jpg", addedAt: 300 },
  { id: "tt0000103", type: "series", name: "The Long Orbit", poster: "https://image.tmdb.org/t/p/original/orbit.jpg", addedAt: 200 },
  { id: "tt0000104", type: "movie", name: "Watched Classic", poster: "https://image.tmdb.org/t/p/original/classic.jpg", addedAt: 100 },
];

const HISTORY: Progress[] = [
  {
    metaId: "tt0000104",
    videoId: "tt0000104",
    type: "movie",
    name: "Watched Classic",
    position: 6000,
    duration: 6000,
    updatedAt: 500,
  },
];

const METAS: readonly (readonly [readonly unknown[], Meta])[] = [
  [
    keys.meta("movie", "tt0000101"),
    {
      id: "tt0000101",
      type: "movie",
      name: "Harbour Lights",
      releaseInfo: "1998",
      imdbRating: "8.2",
      runtime: "86 min",
      genres: ["Drama", "Mystery"],
      videos: [],
    },
  ],
  [
    keys.meta("movie", "tt0000102"),
    {
      id: "tt0000102",
      type: "movie",
      name: "Glass Meridian",
      releaseInfo: "2021",
      imdbRating: "7.8",
      runtime: "148 min",
      genres: ["Sci-Fi"],
      videos: [],
    },
  ],
  [
    keys.meta("series", "tt0000103"),
    {
      id: "tt0000103",
      type: "series",
      name: "The Long Orbit",
      releaseInfo: "2023",
      imdbRating: "8.5",
      runtime: "50 min",
      genres: ["Sci-Fi", "Thriller"],
      videos: [],
    },
  ],
  [
    keys.meta("movie", "tt0000104"),
    {
      id: "tt0000104",
      type: "movie",
      name: "Watched Classic",
      releaseInfo: "1974",
      imdbRating: "8.9",
      runtime: "110 min",
      genres: ["Crime"],
      videos: [],
    },
  ],
];

function makeRng(seed = 17) {
  let state = seed >>> 0;
  return () => {
    state = (1664525 * state + 1013904223) >>> 0;
    return state / 0x1_0000_0000;
  };
}

let latestRoute: Route | null = null;

function RouteProbe() {
  latestRoute = useRouter().current;
  return null;
}

function PlaylistCleaner() {
  const lists = usePlaylists();
  return <span data-testid="pl-count">{lists.length}</span>;
}

afterEach(async () => {
  await unmountRendered();
  closePickForMe();
  latestRoute = null;
});

async function mountDialog(opts: { saved?: LibraryItem[]; history?: Progress[]; rng?: () => number } = {}) {
  const seed: [readonly unknown[], unknown][] = [
    [keys.library, opts.saved ?? SAVED],
    [keys.history, opts.history ?? HISTORY],
    ...METAS,
  ];
  return renderWithQuery(
    <>
      <RouteProbe />
      <PlaylistCleaner />
      <PickForMeDialog rng={opts.rng ?? makeRng(17)} />
    </>,
    { seed, router: true },
  );
}

describe("PickForMeDialog", () => {
  test("stays closed until openPickForMe() is called and renders focused recommendation metadata", async () => {
    await mountDialog();
    expect(document.querySelector("[role='dialog']")).toBeNull();

    await act(async () => openPickForMe());

    const dialog = document.querySelector<HTMLElement>("[role='dialog']");
    expect(dialog).not.toBeNull();
    expect(dialog?.getAttribute("aria-modal")).toBe("true");
    expect(document.getElementById(dialog?.getAttribute("aria-labelledby") ?? "")?.textContent).toBe("Pick For Me");

    // Unwatched excludes Watched Classic -> 3 matching titles.
    expect(document.querySelector("[data-testid='pick-counter']")?.textContent).toBe("1 of 3 matching");
    const pickedTitle = document.querySelector("[data-testid='pick-title']")?.textContent ?? "";
    expect(["Harbour Lights", "Glass Meridian", "The Long Orbit"]).toContain(pickedTitle);

    // Poster uses sizedArt (w342).
    const img = document.querySelector<HTMLImageElement>(".dk-pick-poster-img");
    expect(img?.getAttribute("src")).toContain("/t/p/w342/");
  });

  test("cycles non-repeating via Pick Another button and Space / R keyboard shortcuts", async () => {
    await mountDialog();
    await act(async () => openPickForMe());

    const first = document.querySelector("[data-testid='pick-title']")!.textContent!;
    expect(document.querySelector("[data-testid='pick-counter']")?.textContent).toBe("1 of 3 matching");

    // Click Pick Another -> 2nd distinct title.
    const pickAnotherBtn = [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) =>
      b.textContent?.includes("Pick Another"),
    )!;
    await click(pickAnotherBtn);
    const second = document.querySelector("[data-testid='pick-title']")!.textContent!;
    expect(second).not.toBe(first);
    expect(document.querySelector("[data-testid='pick-counter']")?.textContent).toBe("2 of 3 matching");
    expect(document.querySelector("[data-testid='pick-skips']")?.textContent).toContain("1 skipped");

    // Press R -> 3rd distinct title.
    await press("r", document.querySelector("[role='dialog']")!);
    const third = document.querySelector("[data-testid='pick-title']")!.textContent!;
    expect(new Set([first, second, third]).size).toBe(3);
    expect(document.querySelector("[data-testid='pick-counter']")?.textContent).toBe("3 of 3 matching");

    // Press Space -> wraps around cleanly to pass 2 without repeating `third`.
    await press(" ", document.querySelector("[role='dialog']")!);
    const fourth = document.querySelector("[data-testid='pick-title']")!.textContent!;
    expect(fourth).not.toBe(third);
    expect(document.querySelector("[data-testid='pick-counter']")?.textContent).toBe("1 of 3 matching");
    expect(document.querySelector("[data-testid='pick-skips']")?.textContent).toContain("Pass 2");
  });

  test("switches Source, Type, Length, and Playlist selector filters cleanly", async () => {
    const pl = createPlaylistOf("Late Night", [
      { id: "tt0000101", type: "movie", name: "Harbour Lights" },
    ]);
    try {
      await mountDialog();
      await act(async () => openPickForMe());

      // Playlist dropdown is hidden while Source is Unwatched.
      expect(document.querySelector("select[aria-label='Playlist']")).toBeNull();

      // Switch Source -> My List: now includes Watched Classic (4 total).
      await click(byText(document, "button[role='radio']", "My List"));
      expect(document.querySelector("[data-testid='pick-counter']")?.textContent).toBe("1 of 4 matching");

      // Switch Type -> Shows: only The Long Orbit matches.
      await click(byText(document, "button[role='radio']", "Shows"));
      expect(document.querySelector("[data-testid='pick-counter']")?.textContent).toBe("1 of 1 matching");
      expect(document.querySelector("[data-testid='pick-title']")?.textContent).toBe("The Long Orbit");

      // Switch Type -> Movies and Length -> Short (<90m): only Harbour Lights (86m) fits.
      await click(byText(document, "button[role='radio']", "Movies"));
      expect(document.querySelector("[data-testid='pick-counter']")?.textContent).toBe("1 of 3 matching");
      await click(byText(document, "button[role='radio']", "Short (<90m)"));
      expect(document.querySelector("[data-testid='pick-counter']")?.textContent).toBe("1 of 1 matching");
      expect(document.querySelector("[data-testid='pick-title']")?.textContent).toBe("Harbour Lights");

      // Switch Source -> Playlist: playlist dropdown appears and scopes pool.
      await click(byText(document, "button[role='radio']", "Playlist"));
      const select = document.querySelector<HTMLSelectElement>("select[aria-label='Playlist']");
      expect(select).not.toBeNull();
      expect(select?.value).toBe(pl!.id);
      expect(document.querySelector("[data-testid='pick-title']")?.textContent).toBe("Harbour Lights");
    } finally {
      await unmountRendered();
      if (pl) deletePlaylists([pl.id]);
    }
  });

  test("Open Title navigates to detail route and closes dialog", async () => {
    await mountDialog();
    await act(async () => openPickForMe());

    const pickedTitle = document.querySelector("[data-testid='pick-title']")!.textContent!;
    await click(byText(document, "button", "Open Title"));

    expect(isPickForMeOpen()).toBe(false);
    expect(document.querySelector("[role='dialog']")).toBeNull();
    expect(latestRoute?.name).toBe("detail");
    if (latestRoute?.name === "detail") {
      expect(latestRoute.preview?.name).toBe(pickedTitle);
    }
  });

  test("empty state offers Reset Filters and Browse Home actions", async () => {
    const pl = createPlaylistOf("Shows Only Empty", [
      { id: "tt0000101", type: "movie", name: "Harbour Lights" },
    ]);
    try {
      await mountDialog();
      await act(async () => openPickForMe({ source: "playlist", playlistId: pl!.id, type: "series" }));

      expect(document.querySelector(".dk-pick-empty")).not.toBeNull();
      expect(document.querySelector(".dk-pick-empty-title")?.textContent).toBe("Nothing matches these filters");

      // Clicking Reset Filters surfaces matching titles again.
      await click(byText(document, "button", "Reset Filters"));
      expect(document.querySelector(".dk-pick-empty")).toBeNull();
      expect(document.querySelector("[data-testid='pick-counter']")?.textContent).toBe("1 of 3 matching");
    } finally {
      await unmountRendered();
      if (pl) deletePlaylists([pl.id]);
    }

    // Completely empty library shows Browse Home button.
    closePickForMe();
    await mountDialog({ saved: [], history: [] });
    await act(async () => openPickForMe());
    expect(document.querySelector(".dk-pick-empty-title")?.textContent).toBe("Your list is empty");
    await click(byText(document, "button", "Browse Home"));
    expect(isPickForMeOpen()).toBe(false);
    expect(latestRoute?.name).toBe("home");
  });

  test("Escape key, scrim click, and Close button dismiss the dialog", async () => {
    await mountDialog();

    // Escape dismisses via useLayer.
    await act(async () => openPickForMe());
    expect(document.querySelector("[role='dialog']")).not.toBeNull();
    await press("Escape", document.querySelector("[role='dialog']")!);
    expect(isPickForMeOpen()).toBe(false);
    expect(document.querySelector("[role='dialog']")).toBeNull();

    // Scrim click dismisses.
    await act(async () => openPickForMe());
    await click(document.querySelector("[data-testid='pick-for-me-scrim']"));
    expect(isPickForMeOpen()).toBe(false);
    expect(document.querySelector("[role='dialog']")).toBeNull();

    // Close button dismisses.
    await act(async () => openPickForMe());
    await click(document.querySelector("button[aria-label='Close']"));
    expect(isPickForMeOpen()).toBe(false);
    expect(document.querySelector("[role='dialog']")).toBeNull();
  });
});
