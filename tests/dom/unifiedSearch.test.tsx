import { afterEach, expect, jest, spyOn, test } from "bun:test";
import { act } from "react";
import { DeskSearch } from "../../src/desk/DeskSearch";
import { NavBar } from "../../src/desk/Nav";
import { api } from "../../src/lib/api";
import {
  clearSearchPivot,
  launchSimilarSearch,
  setSearchPhase,
  setSearchText,
  useSearchPivot,
  useUnifiedSearch,
  type UnifiedSearchResult,
} from "../../src/lib/catalog";
import { keys, queryClient } from "../../src/lib/net";
import { RouterProvider, type Entry } from "../../src/lib/router";
import { setPrefs } from "../../src/lib/settings/prefs";
import type {
  MetaPreview,
  SearchResults,
  SmartHit,
  SmartSearchItemV2,
  SmartSearchRequest,
  SmartSearchResponseV2,
} from "../../src/lib/types";
import { PhoneSearch } from "../../src/phone/PhoneSearch";
import { Search } from "../../src/screens/Search";
import { makeQueryClient, renderWithQuery } from "./helpers";
import { advanceTimers, click, flushFake, flushMicrotasks, typeInput, unmountRendered } from "./render";

const meta = (id: string, type: "movie" | "series", name: string, year: string, extra: Partial<MetaPreview> = {}): MetaPreview => ({
  id,
  type,
  name,
  releaseInfo: year,
  poster: `https://images.example.com/${id}.jpg`,
  genres: ["Sci-Fi"],
  ...extra,
});

const smartItem = (
  id: string,
  mediaType: "movie" | "series" | "anime",
  title: string,
  year: number,
  overrides: Partial<SmartHit> = {},
  previewExtra: Partial<MetaPreview> = {},
): SmartSearchItemV2 => {
  const isMovie = overrides.isMovie ?? mediaType === "movie";
  const preview = meta(id, isMovie ? "movie" : "series", title, String(year), previewExtra);
  const hit: SmartHit = {
    id,
    tmdbId: null,
    anilistId: null,
    title,
    mediaType,
    isMovie,
    year,
    runtime: isMovie ? 120 : 45,
    country: "US",
    genres: ["Sci-Fi"],
    acclaim: 0.85,
    notability: 0.8,
    certBucket: 3,
    score: 0.9,
    exactTitle: false,
    matchReasons: [],
    whyTags: [],
    ...overrides,
  };
  return { preview, hit };
};

const smartResp = (query: string, overrides: Partial<SmartSearchResponseV2> = {}): SmartSearchResponseV2 => ({
  query,
  intent: { kind: "semanticVibe" },
  confidence: 0,
  shouldFetchLiveText: true,
  mode: "semantic",
  correctedTitle: null,
  signals: [],
  relaxations: [],
  disambiguationQuery: null,
  disambiguationLabel: null,
  hits: [],
  neighbors: [],
  elapsedMs: 1.2,
  ...overrides,
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function spyBaseApis(opts: {
  smartSearchV2: (req: SmartSearchRequest) => Promise<SmartSearchResponseV2>;
  search: (query: string) => Promise<SearchResults>;
}) {
  const spies = [
    spyOn(api, "smartSearchV2").mockImplementation(opts.smartSearchV2),
    spyOn(api, "search").mockImplementation(opts.search),
    spyOn(api, "hydrateSmartHits").mockResolvedValue([]),
    spyOn(api, "animeBrowse").mockResolvedValue({ items: [], hasNext: false }),
    spyOn(api, "addons").mockResolvedValue([]),
    spyOn(api, "catalog").mockResolvedValue([]),
    spyOn(api, "settings").mockResolvedValue({ colorScheme: "dark" } as never),
  ];
  return () => spies.forEach((s) => s.mockRestore());
}

afterEach(async () => {
  await unmountRendered();
  jest.useRealTimers();
  act(() => {
    setSearchText("");
    clearSearchPivot();
    setSearchPhase("idle");
    setPrefs({ viewingLimit: 0, viewingHideUnrated: false, animeEnabled: false }, { quiet: true });
  });
  queryClient.clear();
});

test('"dune": keeps title mode, ranks all Dune franchise parts in Top Results, and isolates Similar vibe neighbors to More Like Dune', async () => {
  const dune2021 = smartItem("tt1160419", "movie", "Dune", 2021, { exactTitle: true, notability: 0.96, matchReasons: ["Exact title"] });
  const dune1984 = smartItem("tt0087182", "movie", "Dune", 1984, { exactTitle: true, notability: 0.84, matchReasons: ["Exact title"] });
  const bladeRunner = smartItem("tt1856101", "movie", "Blade Runner 2049", 2017, { notability: 0.9, matchReasons: ["Similar vibe"] });
  const arrival = smartItem("tt2543164", "movie", "Arrival", 2016, { notability: 0.88, matchReasons: ["Similar vibe"] });

  const liveCalls: string[] = [];
  const restore = spyBaseApis({
    smartSearchV2: async (req) =>
      smartResp(req.query, {
        intent: { kind: "exactTitle", anchorId: "tt1160419", anchorTitle: "Dune" },
        confidence: 0.96,
        shouldFetchLiveText: true,
        mode: "exact",
        hits: [dune2021, dune1984, bladeRunner, arrival],
        neighbors: [bladeRunner, arrival],
      }),
    search: async (q) => {
      liveCalls.push(q);
      return {
        movies: [
          meta("tt1160419", "movie", "Dune", "2021"),
          meta("tt15239678", "movie", "Dune: Part Two", "2024"),
          meta("tt0087182", "movie", "Dune", "1984"),
        ],
        series: [
          meta("tt10466872", "series", "Dune: Prophecy", "2024"),
          meta("tt0142032", "series", "Frank Herbert's Dune", "2000"),
        ],
        people: [],
      };
    },
  });

  let latest!: UnifiedSearchResult;
  function Probe() {
    latest = useUnifiedSearch({ text: "dune" });
    return null;
  }

  jest.useFakeTimers();
  try {
    setSearchText("dune");
    const view = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <Probe />
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );

    await advanceTimers(150);

    expect(liveCalls).toEqual(["dune"]);
    expect(latest.isSemanticMode).toBe(false);

    const topIds = latest.unifiedTop.map((e) => (e.kind === "meta" ? e.item.id : e.anime.id));
    expect(topIds).toEqual(["tt1160419", "tt0087182", "tt10466872", "tt15239678", "tt0142032"]);
    // Zero semantic neighbor pollution in Top Results, Movies, or Shows.
    expect(topIds).not.toContain("tt1856101");
    expect(topIds).not.toContain("tt2543164");
    expect(latest.movies.map((e) => e.kind === "meta" && e.item.id)).toEqual(["tt1160419", "tt0087182", "tt15239678"]);
    expect(latest.series.map((e) => e.kind === "meta" && e.item.id)).toEqual(["tt10466872", "tt0142032"]);

    // Neighbors stay strictly in "More Like Dune".
    expect(latest.neighborsTitle).toBe("More Like Dune");
    expect(latest.neighbors.map((e) => e.kind === "meta" && e.item.id)).toEqual(["tt1856101", "tt2543164"]);

    // DeskSearch DOM verifies non-semantic Top Results + separate More Like Dune block.
    const blocks = [...view.container.querySelectorAll(".dk-grid-block")];
    const topBlock = blocks.find((b) => b.querySelector(".dk-row-name")?.textContent === "Top Results")!;
    const moreBlock = blocks.find((b) => b.querySelector(".dk-row-name")?.textContent === "More Like Dune")!;
    expect(topBlock.querySelector(".dk-grid-semantic")).toBeNull();
    const topLabels = [...topBlock.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"));
    expect(topLabels).toEqual(["Dune", "Dune", "Dune: Prophecy", "Dune: Part Two", "Frank Herbert's Dune"]);
    const moreLabels = [...moreBlock.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"));
    expect(moreLabels).toEqual(["Blade Runner 2049", "Arrival"]);
  } finally {
    restore();
  }
});

test('"south park": unloaded local index stays non-semantic, calls live search, avoids empty-cache poisoning, and never flashes premature "No matches" while typing', async () => {
  const southParkSeries = meta("tt0121955", "series", "South Park", "1997–", { genres: ["Animation", "Comedy"], certification: "TV-MA" });
  const southParkMovie = meta("tt0158983", "movie", "South Park: Bigger, Longer & Uncut", "1999", { genres: ["Animation", "Comedy"], certification: "R" });

  let phase = "empty" as "empty" | "recovered" | "phoneLiveOnly" | "deferred";
  let pendingLive = deferred<SearchResults>();
  let smartCalls = 0;
  let searchCalls = 0;

  const restore = spyBaseApis({
    smartSearchV2: async (req) => {
      smartCalls++;
      if (phase === "recovered") {
        return smartResp(req.query, {
          intent: { kind: "exactTitle", anchorId: "tt0121955", anchorTitle: "South Park" },
          confidence: 0.95,
          shouldFetchLiveText: true,
          mode: "exact",
          hits: [smartItem("tt0121955", "series", "South Park", 1997, { exactTitle: true, certBucket: 4, matchReasons: ["Exact title"] })],
        });
      }
      // Unloaded / missing polar-search-v2.bin on PC: confidence 0, hits []
      return smartResp(req.query, {
        intent: { kind: "semanticVibe" },
        confidence: 0,
        shouldFetchLiveText: true,
        hits: [],
      });
    },
    search: async () => {
      searchCalls++;
      if (phase === "empty") return { movies: [], series: [], people: [] };
      if (phase === "deferred") return pendingLive.promise;
      return { movies: [southParkMovie], series: [southParkSeries], people: [] };
    },
  });

  jest.useFakeTimers();
  try {
    // 1. Empty/unloaded response must NOT poison React Query cache (staleTime: 0).
    const sharedQc = makeQueryClient([[keys.settings, { colorScheme: "dark" }]]);
    setSearchText("south park");
    const first = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { qc: sharedQc, account: "signed-out" },
    );
    await advanceTimers(150);
    expect(smartCalls).toBeGreaterThanOrEqual(1);
    expect(searchCalls).toBe(1);
    expect(first.container.textContent).toContain("No matches");
    await first.unmount();

    // Recover both local index and live search; remounting with the SAME QueryClient refetches immediately!
    phase = "recovered";
    const second = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { qc: sharedQc, account: "signed-out" },
    );
    await advanceTimers(150);
    expect(searchCalls).toBe(2);
    expect(smartCalls).toBeGreaterThanOrEqual(2);
    const deskPosters = [...second.container.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"));
    expect(deskPosters).toContain("South Park");
    expect(deskPosters).toContain("South Park: Bigger, Longer & Uncut");
    await second.unmount();

    // 2. PhoneSearch with unloaded local index stays non-semantic and shows both Shows & Movies rows.
    phase = "phoneLiveOnly";
    const phoneQc = makeQueryClient([[keys.settings, { colorScheme: "dark" }]]);
    const phoneView = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <PhoneSearch active />
      </RouterProvider>,
      { qc: phoneQc, account: "signed-out" },
    );
    await advanceTimers(150);
    const rowHeadings = [...phoneView.container.querySelectorAll(".ph-row-name")].map((n) => n.textContent?.trim());
    expect(rowHeadings).toContain("Shows");
    expect(rowHeadings).toContain("Movies");
    const phoneLabels = [...phoneView.container.querySelectorAll(".ph-poster")].map((p) => p.getAttribute("aria-label"));
    expect(phoneLabels).toContain("South Park");
    expect(phoneLabels).toContain("South Park: Bigger, Longer & Uncut");
    await phoneView.unmount();

    // 3. Rapid typing "s" -> "so" -> "south park" while live search is in-flight never flashes "No matches".
    phase = "deferred";
    pendingLive = deferred<SearchResults>();
    setSearchText("");
    const typingView = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    const input = typingView.container.querySelector<HTMLInputElement>('input[type="search"]')!;

    await typeInput(input, "s");
    await advanceTimers(20);
    expect(typingView.container.textContent).not.toContain("No matches");

    await typeInput(input, "so");
    await advanceTimers(40); // Phase A settled empty, Phase B still debouncing (110ms)
    expect(typingView.container.textContent).not.toContain("No matches");

    await typeInput(input, "south park");
    await advanceTimers(40); // Phase A settled empty, Phase B now in-flight
    expect(typingView.container.textContent).not.toContain("No matches");
    expect(typingView.container.querySelector('[aria-busy="true"]')).not.toBeNull();

    pendingLive.resolve({ movies: [southParkMovie], series: [southParkSeries], people: [] });
    await flushFake(6);
    const labelsAfterResolve = [...typingView.container.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"));
    expect(labelsAfterResolve).toContain("South Park");
    expect(labelsAfterResolve).toContain("South Park: Bigger, Longer & Uncut");
  } finally {
    restore();
  }
});

test('genuine semantic & pivot queries ("cozy 90s sci-fi", "movies like dune") enter semantic mode, render signal pills, and dismiss signals without stale placeholder data', async () => {
  const galaxyQuest = smartItem("tt0177789", "movie", "Galaxy Quest", 1999, { matchReasons: ["Cozy", "1990s"], whyTags: ["Fun"] });
  const fifthElement = smartItem("tt0119116", "movie", "The Fifth Element", 1997, { matchReasons: ["1990s"], whyTags: ["Sci-Fi"] });
  const martian = smartItem("tt3659388", "movie", "The Martian", 2015, { matchReasons: ["Cozy"], whyTags: ["Sci-Fi"] });
  const arrival = smartItem("tt2543164", "movie", "Arrival", 2016, { matchReasons: ["Like Dune"], whyTags: ["Cerebral"] });

  const smartReqs: SmartSearchRequest[] = [];
  const liveCalls: string[] = [];
  let dismissedDeferred = deferred<SmartSearchResponseV2>();

  const restore = spyBaseApis({
    smartSearchV2: async (req) => {
      smartReqs.push(req);
      if (req.query === "cozy 90s sci-fi") {
        if (req.excludeSignals?.includes("era:1990s")) {
          return dismissedDeferred.promise;
        }
        return smartResp(req.query, {
          intent: { kind: "semanticVibe" },
          confidence: 0.88,
          shouldFetchLiveText: false,
          mode: "semantic",
          signals: [
            { id: "era:1990s", kind: "era", label: "1990s", removable: true, hardFilter: true },
            { id: "tone:cozy", kind: "tone", label: "Cozy", removable: true, hardFilter: false },
          ],
          hits: [galaxyQuest, fifthElement],
        });
      }
      return smartResp(req.query, {
        intent: { kind: "pivotLike", anchorId: "tt1160419", anchorTitle: "Dune" },
        confidence: 0.9,
        shouldFetchLiveText: false,
        mode: "semantic",
        signals: [
          { id: "pivot:tt1160419", kind: "pivot", label: "Like: Dune", removable: true, hardFilter: false },
          { id: "media:movie", kind: "media", label: "Movies", removable: true, hardFilter: true },
        ],
        hits: [arrival],
      });
    },
    search: async (q) => {
      liveCalls.push(q);
      return { movies: [], series: [], people: [] };
    },
  });

  jest.useFakeTimers();
  try {
    // 1. "cozy 90s sci-fi" in DeskSearch
    setSearchText("cozy 90s sci-fi");
    const desk = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);

    expect(liveCalls).toEqual([]);
    expect(desk.container.querySelector(".dk-grid-semantic")).not.toBeNull();
    const signalLabels = () => [...desk.container.querySelectorAll(".dk-signal-pill")].map((el) => el.textContent?.replace("×", "").trim());
    expect(signalLabels()).toEqual(["1990s", "Cozy"]);

    // Dismiss "1990s": while re-query is pending, stale placeholderData must NOT keep "1990s" pill visible!
    dismissedDeferred = deferred<SmartSearchResponseV2>();
    const eraBtn = [...desk.container.querySelectorAll<HTMLButtonElement>(".dk-signal-pill")].find((b) => b.textContent?.includes("1990s"))!;
    await click(eraBtn);
    await flushFake(3);
    expect(smartReqs.at(-1)?.excludeSignals).toEqual(["era:1990s"]);
    expect(signalLabels()).not.toContain("1990s");

    dismissedDeferred.resolve(
      smartResp("cozy 90s sci-fi", {
        intent: { kind: "semanticVibe" },
        confidence: 0.86,
        shouldFetchLiveText: false,
        mode: "semantic",
        signals: [{ id: "tone:cozy", kind: "tone", label: "Cozy", removable: true, hardFilter: false }],
        hits: [martian, galaxyQuest],
      }),
    );
    await flushFake(6);
    expect(signalLabels()).toEqual(["Cozy"]);
    expect([...desk.container.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"))).toEqual(["The Martian", "Galaxy Quest"]);
    await desk.unmount();

    // 2. "movies like dune" in classic <Search />
    setSearchText("movies like dune");
    const classic = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <Search />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);
    expect(liveCalls).toEqual([]);
    expect(classic.container.textContent).toContain("Like: Dune");
    expect(classic.container.textContent).toContain("Movies");
    expect(classic.container.textContent).toContain("Arrival");
  } finally {
    restore();
  }
});

test('disambiguation triggers forceLiteral: true without injecting literal double quotes into live api.search (DeskSearch & PhoneSearch)', async () => {
  const darkShow = smartItem("tt5753856", "series", "Dark", 2017, { exactTitle: true, matchReasons: ["Exact title"] });
  const darkVibeHit = smartItem("tt0114369", "movie", "Se7en", 1995, { matchReasons: ["Dark"] });

  const smartReqs: SmartSearchRequest[] = [];
  const liveCalls: string[] = [];

  const restore = spyBaseApis({
    smartSearchV2: async (req) => {
      smartReqs.push(req);
      if (req.forceLiteral) {
        return smartResp(req.query, {
          intent: { kind: "exactTitle", anchorId: "tt5753856", anchorTitle: "Dark" },
          confidence: 0.96,
          shouldFetchLiveText: true,
          mode: "exact",
          hits: [darkShow],
        });
      }
      return smartResp(req.query, {
        intent: { kind: "semanticVibe" },
        confidence: 0.85,
        shouldFetchLiveText: false,
        mode: "semantic",
        signals: [{ id: "tone:dark", kind: "tone", label: "Dark", removable: true, hardFilter: false }],
        disambiguationQuery: '"Dark"',
        disambiguationLabel: 'Looking for the title "Dark"?',
        hits: [darkVibeHit],
      });
    },
    search: async (q) => {
      liveCalls.push(q);
      return { movies: [], series: [meta("tt5753856", "series", "Dark", "2017–", { genres: ["Sci-Fi", "Mystery"] })], people: [] };
    },
  });

  jest.useFakeTimers();
  try {
    // DeskSearch
    setSearchText("dark");
    const desk = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);
    expect(liveCalls).toEqual([]);
    const disambigBtn = desk.container.querySelector<HTMLButtonElement>(".dk-search-disambig button")!;
    expect(disambigBtn.textContent).toBe('Looking for the title "Dark"?');

    await click(disambigBtn);
    await advanceTimers(150);

    expect(smartReqs.some((r) => r.forceLiteral === true && r.query === "dark")).toBe(true);
    expect(liveCalls).toEqual(["dark"]);
    expect(liveCalls.every((q) => !q.includes('"'))).toBe(true);
    expect(desk.container.querySelector(".dk-grid-semantic")).toBeNull();
    expect([...desk.container.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"))).toContain("Dark");
    await desk.unmount();

    // PhoneSearch
    smartReqs.length = 0;
    liveCalls.length = 0;
    setSearchText("dark");
    const phone = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <PhoneSearch active />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);
    const phoneBtn = [...phone.container.querySelectorAll<HTMLButtonElement>(".ph-search-correction button")].find((b) =>
      b.textContent?.includes('Looking for the title "Dark"?'),
    )!;
    await click(phoneBtn);
    await advanceTimers(150);

    expect(smartReqs.some((r) => r.forceLiteral === true && r.query === "dark")).toBe(true);
    expect(liveCalls).toEqual(["dark"]);
    expect([...phone.container.querySelectorAll(".ph-poster")].map((p) => p.getAttribute("aria-label"))).toContain("Dark");
  } finally {
    restore();
  }
});

test('stale pivotStore clears when leaving Search via NavBar so subsequent "south park" searches are never hijacked', async () => {
  const smartReqs: SmartSearchRequest[] = [];
  const liveCalls: string[] = [];

  const restore = spyBaseApis({
    smartSearchV2: async (req) => {
      smartReqs.push(req);
      return smartResp(req.query, {
        intent: req.pivot
          ? { kind: "pivotLike", anchorId: req.pivot.anchorId, anchorTitle: req.pivot.anchorTitle ?? "Dune" }
          : { kind: "exactTitle", anchorId: "tt0121955", anchorTitle: "South Park" },
        confidence: 0.92,
        shouldFetchLiveText: !req.pivot,
        mode: req.pivot ? "semantic" : "exact",
        hits: req.pivot ? [] : [smartItem("tt0121955", "series", "South Park", 1997, { exactTitle: true })],
      });
    },
    search: async (q) => {
      liveCalls.push(q);
      return { movies: [], series: [meta("tt0121955", "series", "South Park", "1997–")], people: [] };
    },
  });

  let pivotSeen: ReturnType<typeof useSearchPivot> = null;
  function PivotSpy() {
    pivotSeen = useSearchPivot();
    return null;
  }

  jest.useFakeTimers();
  try {
    act(() => launchSimilarSearch("tt1160419", "Dune"));
    const searchEntry: Entry = { key: "k1", route: { name: "search" } };
    const navView = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <PivotSpy />
        <NavBar root={searchEntry} pages={[searchEntry]} homeView={{ kind: "all" }} onHomeView={() => {}} z={10} />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    expect(pivotSeen?.anchorId).toBe("tt1160419");

    const homeBtn = [...navView.container.querySelectorAll<HTMLButtonElement>(".dk-nav-link")].find((b) => b.textContent === "Home")!;
    await click(homeBtn);
    await flushMicrotasks();
    expect(pivotSeen).toBeNull();
    await navView.unmount();

    // Now searching "south park" must have pivot === null and call live search normally.
    setSearchText("south park");
    const desk = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);

    expect(smartReqs.length).toBeGreaterThanOrEqual(1);
    expect(smartReqs.every((r) => r.pivot === null)).toBe(true);
    expect(liveCalls).toEqual(["south park"]);
    expect([...desk.container.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"))).toContain("South Park");
  } finally {
    restore();
  }
});

test('viewing-limit empty-state hint shows on DeskSearch, PhoneSearch, and Search when profile limit hides TV-MA "south park" hits', async () => {
  const smartReqs: SmartSearchRequest[] = [];
  const tvMaSeries = meta("tt0121955", "series", "South Park", "1997–", { genres: ["Animation", "Comedy"], certification: "TV-MA" });

  const restore = spyBaseApis({
    smartSearchV2: async (req) => {
      smartReqs.push(req);
      // Mirror Rust cert_max enforcement: TV-MA is certBucket 4, filtered when certMax < 4.
      const allowed = req.certMax == null || req.certMax >= 4;
      return smartResp(req.query, {
        intent: { kind: "exactTitle", anchorId: "tt0121955", anchorTitle: "South Park" },
        confidence: allowed ? 0.95 : 0.4,
        shouldFetchLiveText: true,
        mode: allowed ? "exact" : "semantic",
        hits: allowed
          ? [smartItem("tt0121955", "series", "South Park", 1997, { exactTitle: true, certBucket: 4 }, { certification: "TV-MA" })]
          : [],
      });
    },
    search: async () => ({ movies: [], series: [tvMaSeries], people: [] }),
  });

  jest.useFakeTimers();
  try {
    act(() => setPrefs({ viewingLimit: 12, viewingHideUnrated: false }, { quiet: true }));
    setSearchText("south park");

    // DeskSearch
    const desk = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);
    expect(smartReqs.at(-1)?.certMax).toBe(2);
    expect(desk.container.textContent).toContain("Some titles may be hidden by this profile's viewing limit.");
    await desk.unmount();

    // PhoneSearch
    const phone = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <PhoneSearch active />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);
    expect(phone.container.textContent).toContain("Some titles may be hidden by this profile's viewing limit.");
    await phone.unmount();

    // Classic Search
    const classic = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <Search />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);
    expect(classic.container.textContent).toContain("Some titles may be hidden by this profile's viewing limit.");
    await classic.unmount();

    // Removing the viewing limit sends certMax: null and shows TV-MA South Park cleanly.
    act(() => setPrefs({ viewingLimit: 0, viewingHideUnrated: false }, { quiet: true }));
    const openView = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);
    expect(smartReqs.at(-1)?.certMax).toBeNull();
    expect([...openView.container.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"))).toContain("South Park");
  } finally {
    restore();
  }
});

test('semantic queries ("slow burn korean revenge thriller", "a24 movies" on empty live) render semantic matches while gibberish stays empty', async () => {
  const oldboy = smartItem("tt0364569", "movie", "Oldboy", 2003, { matchReasons: ["Slow burn", "Revenge", "KR"] });
  const devil = smartItem("tt1588170", "movie", "I Saw the Devil", 2010, { matchReasons: ["Slow burn", "Revenge", "KR"] });
  const aftersun = smartItem("tt19770238", "movie", "Aftersun", 2022, { matchReasons: ["Drama"] });
  const noise = smartItem("tt0043338", "movie", "Ace in the Hole", 1951);

  const liveCalls: string[] = [];
  const restore = spyBaseApis({
    smartSearchV2: async (req) => {
      if (req.query === "slow burn korean revenge thriller") {
        return smartResp(req.query, {
          intent: { kind: "semanticVibe" },
          confidence: 0.86,
          shouldFetchLiveText: false,
          mode: "semantic",
          signals: [
            { id: "tone:slow_burn", kind: "tone", label: "Slow burn", removable: true, hardFilter: false },
            { id: "country:KR", kind: "country", label: "Korean", removable: true, hardFilter: false },
            { id: "tone:revenge", kind: "tone", label: "Revenge", removable: true, hardFilter: false },
            { id: "genre:thriller", kind: "genre", label: "Thriller", removable: true, hardFilter: false },
          ],
          hits: [oldboy, devil],
        });
      }
      if (req.query === "a24 movies") {
        return smartResp(req.query, {
          intent: { kind: "semanticVibe" },
          confidence: 0.62,
          shouldFetchLiveText: true,
          mode: "semantic",
          signals: [{ id: "media:movie", kind: "media", label: "Movies", removable: true, hardFilter: true }],
          hits: [aftersun],
        });
      }
      return smartResp(req.query, {
        intent: { kind: "semanticVibe" },
        confidence: 0.25,
        shouldFetchLiveText: true,
        mode: "semantic",
        signals: [],
        hits: [noise],
      });
    },
    search: async (q) => {
      liveCalls.push(q);
      return { movies: [], series: [], people: [] };
    },
  });

  jest.useFakeTimers();
  try {
    // 1. High-confidence semantic query renders immediately with zero live calls
    setSearchText("slow burn korean revenge thriller");
    const desk = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);

    expect(liveCalls).toEqual([]);
    expect(desk.container.textContent).not.toContain("No matches");
    expect(desk.container.querySelector(".dk-grid-semantic")).not.toBeNull();
    expect([...desk.container.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"))).toEqual([
      "Oldboy",
      "I Saw the Devil",
    ]);
    await desk.unmount();

    // 2. Moderate-confidence semantic query with signal falls back to semantic hits when live settles empty
    setSearchText("a24 movies");
    const a24View = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);

    expect(liveCalls).toEqual(["a24 movies"]);
    expect(a24View.container.textContent).not.toContain("No matches");
    expect(a24View.container.querySelector(".dk-grid-semantic")).not.toBeNull();
    expect([...a24View.container.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"))).toEqual(["Aftersun"]);
    await a24View.unmount();

    // 3. Single-word gibberish with low confidence (0.25) and no signals stays empty ("No matches")
    setSearchText("asdfghjkl");
    const gibView = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(150);

    expect(gibView.container.textContent).toContain("No matches for");
    expect(gibView.container.querySelectorAll(".dk-poster")).toHaveLength(0);
    await gibView.unmount();
  } finally {
    restore();
  }
});

test("semantic glimmer engages immediately on semantic detection, never resets mid-typing, fires done-ring once, and retains hydrated posters without skeleton flicker", async () => {
  const galaxyQuest = smartItem("tt0177789", "movie", "Galaxy Quest", 1999, { matchReasons: ["Funny", "Sci-Fi"] });
  const paul = smartItem("tt1092026", "movie", "Paul", 2011, { matchReasons: ["Funny", "Sci-Fi"] });
  const a24Hit = smartItem("tt19770238", "movie", "Aftersun", 2022);

  let pendingStep: ReturnType<typeof deferred<SmartSearchResponseV2>> | null = null;
  const hydrateCalls: string[][] = [];

  const restore = spyBaseApis({
    smartSearchV2: async (req) => {
      if (pendingStep) return pendingStep.promise;
      if (req.query === "a24") {
        return smartResp(req.query, {
          intent: { kind: "exactTitle", anchorId: "tt19770238", anchorTitle: "Aftersun" },
          confidence: 0.9,
          shouldFetchLiveText: true,
          mode: "exact",
          hits: [a24Hit],
        });
      }
      return smartResp(req.query, {
        intent: { kind: "semanticVibe" },
        confidence: 0.88,
        shouldFetchLiveText: false,
        mode: "semantic",
        signals: [
          { id: "tone:funny", kind: "tone", label: "Fun", removable: true, hardFilter: false },
          { id: "genre:sci-fi", kind: "genre", label: "Sci-Fi", removable: true, hardFilter: false },
        ],
        hits: [galaxyQuest, paul],
      });
    },
    search: async () => ({
      movies: [meta("tt19770238", "movie", "Aftersun", "2022")],
      series: [],
      people: [],
    }),
  });
  const hydSpy = spyOn(api, "hydrateSmartHits").mockImplementation(async (items) => {
    hydrateCalls.push(items.map((i) => i.id));
    return items.map((i) => ({
      id: i.id,
      poster: `https://image.tmdb.org/t/p/w500/${i.id}.jpg`,
      imdbRating: "7.8",
    }));
  });

  jest.useFakeTimers();
  try {
    // 1. Plain title search ("a24") stays idle (no glimmer, no done ring)
    setSearchText("a24");
    const desk = await renderWithQuery(
      <RouterProvider initial={[{ name: "search" }]}>
        <DeskSearch active chrome="tabs" />
      </RouterProvider>,
      { seed: [[keys.settings, { colorScheme: "dark" }]], account: "signed-out" },
    );
    await advanceTimers(200);
    const field = desk.container.querySelector<HTMLElement>(".dk-field")!;
    expect(field.dataset.phase).toBeUndefined();
    expect(field.querySelector(".dk-search-done-ring")).toBeNull();

    // 2. Semantic detection ("a24 slow") engages glimmer IMMEDIATELY (even though Rust answers instantly!)
    act(() => setSearchText("a24 slow"));
    await advanceTimers(50);
    expect(field.dataset.phase).toBe("searching");
    const beamEl = field.querySelector(".dk-search-beam");
    expect(beamEl).not.toBeNull();
    expect(field.querySelector(".dk-search-done-ring")).toBeNull();

    // Wait for hydration to land TMDB posters on Galaxy Quest & Paul
    await flushFake(6);
    expect(hydrateCalls.length).toBeGreaterThanOrEqual(1);

    // 3. Typing more characters while a new Phase A query is in flight:
    //    - beam DOM node stays identical (never resets!)
    //    - phase stays continuously "searching" (never prematurely fires done-ring!)
    //    - existing cards stay mounted (ZERO skeleton flash!) and keep hydrated TMDB posters!
    pendingStep = deferred<SmartSearchResponseV2>();
    act(() => setSearchText("a24 slow burn"));
    await advanceTimers(150);
    expect(field.dataset.phase).toBe("searching");
    expect(field.querySelector(".dk-search-beam")).toBe(beamEl);
    expect(field.querySelector(".dk-search-done-ring")).toBeNull();
    expect(desk.container.querySelectorAll(".dk-skeleton")).toHaveLength(0);
    expect([...desk.container.querySelectorAll(".dk-poster")].map((p) => p.getAttribute("aria-label"))).toEqual([
      "Galaxy Quest",
      "Paul",
    ]);

    pendingStep.resolve(
      smartResp("a24 slow burn", {
        intent: { kind: "semanticVibe" },
        confidence: 0.88,
        shouldFetchLiveText: false,
        mode: "semantic",
        signals: [
          { id: "tone:slow_burn", kind: "tone", label: "Slow burn", removable: true, hardFilter: false },
        ],
        hits: [galaxyQuest, paul],
      }),
    );
    pendingStep = null;
    await advanceTimers(200);
    // Still within typing-quiet window (< 560ms): no premature done ring yet!
    expect(field.dataset.phase).toBe("searching");
    expect(field.querySelector(".dk-search-done-ring")).toBeNull();

    // Hydrated IDs from before must NOT be re-requested redundantly (Galaxy Quest hydrated once total)!
    expect(hydrateCalls.filter((batch) => batch.includes("tt0177789"))).toHaveLength(1);
    const gqImg = desk.container.querySelector<HTMLImageElement>('.dk-poster[aria-label="Galaxy Quest"] img');
    expect(gqImg?.getAttribute("src")).toBe("https://image.tmdb.org/t/p/w342/tt0177789.jpg");

    // 4. Once typing quiets (>= 560ms), phase transitions cleanly ONCE to "settled" and plays done-ring ONCE.
    await advanceTimers(450);
    expect(field.dataset.phase).toBe("settled");
    const ring = field.querySelector(".dk-search-done-ring");
    expect(ring !== null).toBe(true);
    act(() => { ring!.dispatchEvent(new Event("animationend", { bubbles: true })); });
    expect(field.querySelector(".dk-search-done-ring") === null).toBe(true);
    await desk.unmount();
  } finally {
    hydSpy.mockRestore();
    restore();
  }
});
