import { afterEach, expect, jest, spyOn, test } from "bun:test";
import { TitleDetails } from "../../src/components/title/TitleDetails";
import { api } from "../../src/lib/api";
import { setSearchText } from "../../src/lib/catalog";
import { RouterProvider, useRouter, type Route } from "../../src/lib/router";
import type { Meta, MetaPreview, SearchResults } from "../../src/lib/types";
import { Discover } from "../../src/screens/Discover";
import { Search } from "../../src/screens/Search";
import { renderWithQuery } from "./helpers";
import { advanceTimers, click, tick } from "./render";

afterEach(() => {
  jest.useRealTimers();
  setSearchText("");
});

test("Search renders People hits, opens Person page on click, and handles errors with Retry", async () => {
  const results: SearchResults = {
    movies: [{ id: "tt0000201", type: "movie", name: "Example Film", poster: "https://images.example.com/f.jpg", releaseInfo: "2024" }],
    series: [],
    people: [{ id: 42, name: "Ines Marchetti", knownFor: "Directing", photo: "https://images.example.com/p.jpg" }],
  };
  let shouldFail = true;
  const spies = [
    spyOn(api, "search").mockImplementation(async () => { if (shouldFail) throw new Error("network down"); return results; }),
    spyOn(api, "addons").mockResolvedValue([]),
  ];
  let current: Route = { name: "search" };
  const SpyRoute = () => ((current = useRouter().current), null);
  jest.useFakeTimers();
  try {
    setSearchText("Ines");
    const view = await renderWithQuery(<RouterProvider initial={[{ name: "search" }]}><SpyRoute /><Search /></RouterProvider>);
    await advanceTimers(260);
    const retryBtn = [...view.container.querySelectorAll("button")].find((b) => b.textContent?.includes("Try Again"));
    expect(retryBtn).toBeDefined();

    shouldFail = false;
    await click(retryBtn!);
    await advanceTimers(80);
    const personBtn = view.container.querySelector<HTMLButtonElement>(".search-person-card");
    expect(personBtn?.textContent).toContain("Ines Marchetti");
    await click(personBtn);
    expect(current).toEqual({ name: "person", id: 42, title: "Ines Marchetti" });
  } finally {
    spies.forEach((s) => s.mockRestore());
  }
});

test("TitleDetails makes genres navigate to Discover and writers navigate to Person", async () => {
  const ratingsSpy = spyOn(api, "ratings").mockResolvedValue({});
  const meta: Meta = {
    id: "tt0000301", type: "movie", name: "Example Film", genres: ["Sci-Fi", "Drama"], videos: [],
    details: { writers: ["Paul Achebe"] }, crew: [{ name: "Paul Achebe", character: "Writer", tmdbId: 88 }],
  };
  let current: Route = { name: "detail", type: "movie", id: "tt0000301" };
  const SpyRoute = () => ((current = useRouter().current), null);
  try {
    const view = await renderWithQuery(<RouterProvider initial={[{ name: "detail", type: "movie", id: "tt0000301" }]}><SpyRoute /><TitleDetails meta={meta} /></RouterProvider>);
    const buttons = [...view.container.querySelectorAll<HTMLButtonElement>("button.name-link")];
    const [scifiBtn, writerBtn] = [buttons.find((b) => b.textContent === "Sci-Fi"), buttons.find((b) => b.textContent === "Paul Achebe")];
    expect(scifiBtn).toBeDefined();
    expect(writerBtn).toBeDefined();
    await click(scifiBtn!);
    expect(current).toEqual({ name: "discover", type: "movie", genre: "Sci-Fi" });
    await click(writerBtn!);
    expect(current).toEqual({ name: "person", id: 88, title: "Paul Achebe" });
  } finally {
    ratingsSpy.mockRestore();
  }
});

test("Discover shows a helpful empty state with Reset Filters when zero titles match", async () => {
  const spies = [
    spyOn(api, "catalog").mockResolvedValue([] as MetaPreview[]),
    spyOn(api, "addons").mockResolvedValue([]),
    spyOn(api, "continueWatching").mockResolvedValue([]),
    spyOn(api, "watchHistory").mockResolvedValue([]),
    spyOn(api, "library").mockResolvedValue([]),
  ];
  try {
    const view = await renderWithQuery(<RouterProvider initial={[{ name: "discover", type: "movie", genre: "Western" }]}><Discover type="movie" genre="Western" /></RouterProvider>);
    await tick(0);
    expect(view.container.textContent).toContain("No titles match these filters.");
    expect([...view.container.querySelectorAll("button")].find((b) => b.textContent?.includes("Reset Filters"))).toBeDefined();
  } finally {
    spies.forEach((s) => s.mockRestore());
  }
});
