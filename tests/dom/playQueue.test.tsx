import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { act } from "react";
import { CardMenuHost, cardMenu } from "../../src/components/CardMenu";
import { NavBar } from "../../src/desk/Nav";
import { QueueDrawer, QueueToast } from "../../src/desk/QueueDrawer";
import { forgetPlaylists, setPlaylistSpace, usePlaylists } from "../../src/lib/library/playlists";
import {
  MAX_QUEUE_ITEMS,
  addToQueue,
  clearQueue,
  forgetPlayQueue,
  getPlayQueue,
  playNext,
  removeFromQueueByKey,
  setPlayQueueSpace,
} from "../../src/lib/playback/playQueue";
import { useRouter, type Entry, type Route } from "../../src/lib/router";
import type { MetaPreview, Progress } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { byText, click, tick, unmountRendered } from "./render";

const SPACE = "dom-play-queue";
const homeEntry: Entry = { key: 1, route: { name: "home" } };

function RouteSpy({ onRoute }: { onRoute: (r: Route) => void }) {
  const { current } = useRouter();
  onRoute(current);
  return null;
}

function PlaylistCountSpy() {
  const lists = usePlaylists();
  return <output data-testid="playlist-spy">{lists.map((p) => `${p.name}(${p.items.length})`).join("|")}</output>;
}

beforeEach(() => {
  setPlayQueueSpace(SPACE);
  setPlaylistSpace(SPACE);
  clearQueue();
});

afterEach(async () => {
  await unmountRendered();
  clearQueue();
  forgetPlayQueue(SPACE);
  forgetPlaylists(SPACE);
});

describe("Play Queue UI & CardMenu integration", () => {
  test("NavBar hides Queue button when empty and shows tabular count badge when populated", async () => {
    const { container } = await renderWithQuery(
      <NavBar root={homeEntry} pages={[homeEntry]} homeView={{ kind: "all" }} onHomeView={() => {}} z={20} />,
      { router: true, account: "signed-out" },
    );

    expect(container.querySelector(".dk-queue-trigger")).toBeNull();

    await act(async () => {
      addToQueue({ metaId: "tt010", type: "movie", name: "Arrival" }, { silent: true });
    });
    const trigger = container.querySelector<HTMLButtonElement>(".dk-queue-trigger")!;
    expect(trigger).not.toBeNull();
    expect(trigger.querySelector(".dk-queue-badge")?.textContent).toBe("1");

    await act(async () => {
      addToQueue({ metaId: "tt011", type: "series", name: "Andor", videoId: "tt011:1:4", season: 1, episode: 4, episodeTitle: "Aldhani" }, { silent: true });
    });
    expect(trigger.querySelector(".dk-queue-badge")?.textContent).toBe("2");

    await act(async () => {
      clearQueue();
    });
    expect(container.querySelector(".dk-queue-trigger")).toBeNull();
  });

  test("QueueDrawer opens, reorders via Up/Down, removes items, saves as playlist, and clears", async () => {
    addToQueue({ metaId: "tt101", type: "movie", name: "Dune", poster: "https://art.example/dune.jpg" }, { silent: true });
    addToQueue(
      {
        metaId: "tt102",
        type: "series",
        name: "Severance",
        videoId: "tt102:1:4",
        season: 1,
        episode: 4,
        episodeTitle: "The You You Are",
      },
      { silent: true },
    );
    addToQueue({ metaId: "tt102", type: "series", name: "Severance", videoId: "tt102:1:5", season: 1, episode: 5, episodeTitle: "The Grim Barbarity" }, { silent: true });

    const { container } = await renderWithQuery(
      <>
        <QueueDrawer />
        <PlaylistCountSpy />
      </>,
      { router: true },
    );

    await click(container.querySelector(".dk-queue-trigger"));
    await tick(30);

    const panel = document.querySelector(".dk-queue-panel")!;
    expect(panel).not.toBeNull();
    const rowTitles = () => [...panel.querySelectorAll(".dk-queue-item-title")].map((el) => el.textContent);
    const rowSubs = () => [...panel.querySelectorAll(".dk-queue-sub")].map((el) => el.textContent);

    expect(rowTitles()).toEqual(["Dune", "Severance", "Severance"]);
    expect(rowSubs()).toEqual(["Movie", "S1:E4 · The You You Are", "S1:E5 · The Grim Barbarity"]);

    // First item's Move up is disabled; last item's Move down is disabled.
    const moveUpFirst = panel.querySelector<HTMLButtonElement>("button[aria-label='Move Dune up']")!;
    expect(moveUpFirst.disabled).toBe(true);

    // Move second item up to top.
    const rows = [...panel.querySelectorAll<HTMLLIElement>(".dk-queue-row")];
    await click(rows[1].querySelector("button[aria-label='Move Severance up']"));
    await tick(20);
    expect(rowTitles()).toEqual(["Severance", "Dune", "Severance"]);
    expect(rowSubs()[0]).toBe("S1:E4 · The You You Are");

    // Drag-to-reorder: drag index 2 onto index 0.
    const currentRows = [...panel.querySelectorAll<HTMLLIElement>(".dk-queue-row")];
    await act(async () => {
      currentRows[2].dispatchEvent(new Event("dragstart", { bubbles: true, cancelable: true }));
    });
    await act(async () => {
      currentRows[0].dispatchEvent(new Event("dragover", { bubbles: true, cancelable: true }));
    });
    await act(async () => {
      currentRows[0].dispatchEvent(new Event("drop", { bubbles: true, cancelable: true }));
      currentRows[2].dispatchEvent(new Event("dragend", { bubbles: true }));
    });
    await tick(20);
    expect(rowSubs()).toEqual(["S1:E5 · The Grim Barbarity", "S1:E4 · The You You Are", "Movie"]);

    // Save as Playlist deduplicates by title (tt102 appears twice in queue -> 2 unique titles).
    await click(byText(panel, "button", "Save as Playlist"));
    await tick(30);
    expect(container.querySelector("[data-testid='playlist-spy']")?.textContent).toContain("(2)");
    expect(document.querySelector(".toast[data-kind='play-queue'] strong")?.textContent).toBe("Saved as Playlist");

    // Remove Dune from queue.
    await click(panel.querySelector("button[aria-label='Remove Dune from queue']"));
    await tick(20);
    expect(rowTitles()).toEqual(["Severance", "Severance"]);

    // Clear queue closes drawer and hides trigger.
    await click(byText(panel, "button", "Clear"));
    await tick(30);
    expect(getPlayQueue()).toEqual([]);
    expect(document.querySelector(".dk-queue-panel")).toBeNull();
    expect(container.querySelector(".dk-queue-trigger")).toBeNull();
  });

  test("QueueDrawer Play Queue and row Play pop item and navigate to player or detail", async () => {
    const routes: Route[] = [];
    addToQueue({ metaId: "tt201", type: "movie", name: "Heat", videoId: "tt201" }, { silent: true });
    addToQueue({ metaId: "tt202", type: "series", name: "The Wire" }, { silent: true });

    const { container } = await renderWithQuery(
      <>
        <QueueDrawer />
        <RouteSpy onRoute={(r) => routes.push(r)} />
      </>,
      { router: true },
    );

    // Play Queue starts index 0 (movie -> player route) and pops it.
    await click(container.querySelector(".dk-queue-trigger"));
    await tick(30);
    await click(byText(document.body, ".dk-queue-panel button", "Play Queue"));
    await tick(30);
    expect(routes.at(-1)).toEqual({ name: "player", type: "movie", metaId: "tt201", videoId: "tt201" });
    expect(getPlayQueue().map((q) => q.metaId)).toEqual(["tt202"]);

    // Open again and click row Play on bare series (no videoId -> detail route).
    await click(container.querySelector(".dk-queue-trigger"));
    await tick(30);
    await click(document.querySelector(".dk-queue-panel button[aria-label='Play The Wire']"));
    await tick(30);
    expect(routes.at(-1)).toMatchObject({ name: "detail", type: "series", id: "tt202" });
    expect(getPlayQueue()).toEqual([]);
  });

  test("CardMenu adds Play Next / Add to Queue / Remove from Queue and preserves episode metadata", async () => {
    const movie: MetaPreview = { id: "tt301", type: "movie", name: "Sicario", poster: "https://art.example/sicario.jpg" };
    const show: MetaPreview = { id: "tt302", type: "series", name: "Dark", poster: "https://art.example/dark.jpg" };
    const ep: Progress = {
      metaId: "tt302",
      videoId: "tt302:1:3",
      type: "series",
      name: "Dark",
      season: 1,
      episode: 3,
      episodeTitle: "Past and Present",
      position: 0,
      duration: 3000,
      updatedAt: 0,
    };

    const { container } = await renderWithQuery(
      <>
        <button data-testid="movie-card" {...cardMenu(movie)}>Sicario</button>
        <button data-testid="ep-card" {...cardMenu(show, ep, { episode: true })}>Dark S1E3</button>
        <CardMenuHost />
        <QueueToast />
      </>,
      { router: true },
    );

    const openMenu = async (testId: string) => {
      const btn = container.querySelector(`[data-testid='${testId}']`)!;
      await act(async () => void btn.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 60, clientY: 60 })));
      await tick(25);
      return document.querySelector("[role=menu]")!;
    };

    // Right-click movie card: primary action "Go to Movie" stays first; queue actions appear neatly.
    let menu = await openMenu("movie-card");
    let labels = [...menu.querySelectorAll("[role^=menuitem]")].map((i) => i.textContent);
    expect(labels[0]).toBe("Go to Movie");
    expect(labels).toContain("Play Next");
    expect(labels).toContain("Add to Queue");

    // Click "Add to Queue" -> adds movie and shows toast.
    await click(byText(menu, "[role=menuitem]", "Add to Queue"));
    await tick(30);
    expect(getPlayQueue().map((q) => q.metaId)).toEqual(["tt301"]);
    expect(document.querySelector(".toast[data-kind='play-queue'] strong")?.textContent).toBe("Added to Queue");

    // Right-click episode card -> click "Play Next" -> inserts at index 0 preserving episode fields.
    menu = await openMenu("ep-card");
    await click(byText(menu, "[role=menuitem]", "Play Next"));
    await tick(30);
    expect(getPlayQueue()).toHaveLength(2);
    expect(getPlayQueue()[0]).toMatchObject({
      metaId: "tt302",
      videoId: "tt302:1:3",
      season: 1,
      episode: 3,
      episodeTitle: "Past and Present",
    });
    expect(document.querySelector(".toast[data-kind='play-queue'] strong")?.textContent).toBe("Added to Play Next");

    // Right-click movie card again -> "Add to Queue" has become "Remove from Queue".
    menu = await openMenu("movie-card");
    labels = [...menu.querySelectorAll("[role^=menuitem]")].map((i) => i.textContent);
    expect(labels).toContain("Remove from Queue");
    expect(labels).not.toContain("Add to Queue");

    await click(byText(menu, "[role=menuitem]", "Remove from Queue"));
    await tick(30);
    expect(getPlayQueue().map((q) => q.metaId)).toEqual(["tt302"]);
  });

  test("queue toast shows the title's poster and Undo removes only a newly added item", async () => {
    await renderWithQuery(<QueueToast />);
    await act(async () => void addToQueue({ metaId: "tt401", type: "movie", name: "Heat", poster: "https://art.example/heat.jpg" }));
    await tick(30);
    const toast = document.querySelector(".toast[data-kind='play-queue']")!;
    expect(toast.querySelector("img.dk-queue-toast-poster")).not.toBeNull();
    await click(byText(toast, "button", "Undo"));
    await tick(30);
    expect(getPlayQueue()).toHaveLength(0);

    // Play Next on an item already queued only moves it, so there is nothing to undo.
    await act(async () => {
      addToQueue({ metaId: "tt402", type: "movie", name: "Ronin" }, { silent: true });
      addToQueue({ metaId: "tt403", type: "movie", name: "Collateral" }, { silent: true });
      playNext({ metaId: "tt403", type: "movie", name: "Collateral" });
    });
    await tick(30);
    const moved = document.querySelector(".toast[data-kind='play-queue']")!;
    expect(moved.querySelector("strong")?.textContent).toBe("Added to Play Next");
    expect([...moved.querySelectorAll("button")].some((b) => b.textContent === "Undo")).toBe(false);
  });

  test("playNext refuses new items when queue is full instead of dropping the 100th title", async () => {
    await renderWithQuery(<QueueToast />);
    for (let i = 0; i < MAX_QUEUE_ITEMS; i++) {
      addToQueue({ metaId: `ttfull-${i}`, type: "movie", name: `Film ${i}` }, { silent: true });
    }
    expect(getPlayQueue()).toHaveLength(MAX_QUEUE_ITEMS);

    let rejected: ReturnType<typeof playNext> = null;
    await act(async () => {
      rejected = playNext({ metaId: "ttfull-overflow", type: "movie", name: "Overflow Film" });
    });
    await tick(30);

    expect(rejected).toBeNull();
    expect(getPlayQueue()).toHaveLength(MAX_QUEUE_ITEMS);
    expect(getPlayQueue()[0].metaId).toBe("ttfull-0");
    expect(getPlayQueue()[MAX_QUEUE_ITEMS - 1].metaId).toBe(`ttfull-${MAX_QUEUE_ITEMS - 1}`);
    const fullToast = document.querySelector(".toast[data-kind='play-queue']")!;
    expect(fullToast.querySelector("strong")?.textContent).toBe("Queue is full");
    expect([...fullToast.querySelectorAll("button")].some((b) => b.textContent === "Undo")).toBe(false);

    // Reordering an item already in a full queue still moves it to index 0 without dropping anything.
    await act(async () => {
      const moved = playNext({ metaId: `ttfull-${MAX_QUEUE_ITEMS - 1}`, type: "movie", name: `Film ${MAX_QUEUE_ITEMS - 1}` }, { silent: true });
      expect(moved?.metaId).toBe(`ttfull-${MAX_QUEUE_ITEMS - 1}`);
    });
    expect(getPlayQueue()).toHaveLength(MAX_QUEUE_ITEMS);
    expect(getPlayQueue()[0].metaId).toBe(`ttfull-${MAX_QUEUE_ITEMS - 1}`);
    expect(getPlayQueue()[MAX_QUEUE_ITEMS - 1].metaId).toBe(`ttfull-${MAX_QUEUE_ITEMS - 2}`);
  });

  test("removeFromQueueByKey clears a show-level entry when an episode of that show starts playing", () => {
    addToQueue({ metaId: "ttshow-1", type: "series", name: "Dark" }, { silent: true });
    addToQueue({ metaId: "ttshow-1", type: "series", name: "Dark", videoId: "ttshow-1:1:1", season: 1, episode: 1 }, { silent: true });
    addToQueue({ metaId: "ttshow-1", type: "series", name: "Dark", videoId: "ttshow-1:1:2", season: 1, episode: 2 }, { silent: true });
    addToQueue({ metaId: "ttshow-2", type: "series", name: "Andor" }, { silent: true });

    expect(removeFromQueueByKey("ttshow-1", "ttshow-1:1:1")).toBe(true);
    expect(getPlayQueue().map((q) => q.videoId ?? q.metaId)).toEqual(["ttshow-1:1:2", "ttshow-2"]);
  });
});
