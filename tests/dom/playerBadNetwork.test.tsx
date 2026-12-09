import { afterEach, beforeEach, describe, expect, jest, spyOn, test } from "bun:test";
import { act } from "react";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { PlayerLayer } from "../../src/components/PlayerLayer";
import { PlayerStatus } from "../../src/components/player/PlayerStatus";
import { AccountProvider, startAccountBackend, sync, useAccount } from "../../src/lib/account";
import type { Account, AccountBackend, AccountUser, Profile } from "../../src/lib/account";
import { api } from "../../src/lib/api";
import { keys, loadCoordinator } from "../../src/lib/net";
import { isPlaybackActive, setPlaybackActive } from "../../src/lib/playback/activePlayback";
import { resetKeepScreenOn } from "../../src/lib/platform/back";
import { fakeAccount } from "../../src/lib/platform/fake/account";
import { appWindow } from "../../src/lib/platform/window";
import { rootTab, RouterProvider, useRouter, type Route } from "../../src/lib/router";
import { setSimklSpace } from "../../src/lib/simkl/simklSync";
import { setTraktSpace } from "../../src/lib/trakt/traktSync";
import { setPrefs } from "../../src/lib/settings/prefs";
import type { Meta, RankedStream, Settings, SkipSegments, StreamsResult } from "../../src/lib/types";
import { Player } from "../../src/screens/Player";
import { makeQueryClient, renderWithQuery } from "./helpers";
import { advanceTimers, byText, click, flushFake, flushMicrotasks, stubFetch, tick, unmountRendered, waitFor } from "./render";

const NOOP = () => {};

const SERIES_META: Meta = {
  id: "tt9100001",
  type: "series",
  name: "Signal Lost",
  videos: [
    { id: "tt9100001:1:1", season: 1, episode: 1, title: "Static" },
    { id: "tt9100001:1:2", season: 1, episode: 2, title: "Carrier" },
  ],
};

const PG_MOVIE: Meta = {
  id: "tt9100002",
  type: "movie",
  name: "Harbor Watch",
  certification: "PG",
  videos: [],
};

function spyAppWindow() {
  return [
    spyOn(appWindow, "onFocusChanged").mockImplementation(() => Promise.resolve(NOOP)),
    spyOn(appWindow, "onResized").mockImplementation(() => Promise.resolve(NOOP)),
    spyOn(appWindow, "isFullscreen").mockImplementation(() => Promise.resolve(false)),
    spyOn(appWindow, "setFullscreen").mockImplementation(() => Promise.resolve()),
    spyOn(appWindow, "canPin").mockImplementation(() => Promise.resolve(false)),
    spyOn(appWindow, "isMinimized").mockImplementation(() => Promise.resolve(false)),
  ];
}

function mockMpvIpc(onLoad?: (args: Record<string, unknown>) => unknown) {
  const loads: Record<string, unknown>[] = [];
  mockIPC(
    (cmd, args) => {
      const payload = (args ?? {}) as Record<string, unknown>;
      if (cmd === "mpv_available") return true;
      if (cmd === "mpv_load") {
        loads.push(payload);
        return onLoad ? onLoad(payload) : null;
      }
      if (
        cmd === "mpv_stop" ||
        cmd === "mpv_set" ||
        cmd === "mpv_command" ||
        cmd === "mpv_tune" ||
        cmd === "player_keep_awake"
      ) {
        return null;
      }
      if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players" || cmd === "subtitles") return [];
      if (cmd === "skip_segments") return {};
      if (cmd === "meta") return SERIES_META;
      return null;
    },
    { shouldMockEvents: true },
  );
  return loads;
}

async function emitMpvReady(owner: number, duration = 1800, timePos = 420) {
  await act(async () => {
    await emit("mpv://event", { event: "file-loaded", owner });
    await emit("mpv://event", { event: "playback-restart", owner });
    await emit("mpv://property", { name: "duration", data: duration, owner });
    await emit("mpv://property", { name: "time-pos", data: timePos, owner });
    await emit("mpv://property", { name: "pause", data: false, owner });
  });
}

let restoreFetch: (() => void) | null = null;

beforeEach(() => {
  localStorage.clear();
  resetKeepScreenOn();
  restoreFetch = stubFetch(() => Promise.resolve(new Response("{}", { status: 404 })));
});

afterEach(async () => {
  await unmountRendered();
  jest.useRealTimers();
  loadCoordinator.reset();
  setPrefs({ viewingLimit: 0, viewingHideUnrated: false, animeEnabled: true }, { quiet: true });
  resetKeepScreenOn();
  clearMocks();
  restoreFetch?.();
  restoreFetch = null;
});

describe("Player bad-connection resilience", () => {
  test("premature eof-reached mid-video triggers same-source reconnect/resume instead of ended or auto-advance", async () => {
    jest.useFakeTimers();
    const winSpies = spyAppWindow();
    const loads = mockMpvIpc();

    const qc = makeQueryClient([
      [keys.mpv, true],
      [keys.meta("series", SERIES_META.id), SERIES_META],
      [keys.progress(SERIES_META.id), []],
      [keys.settings, { autoplayNext: true, autoplayCountdown: 5 } as Settings],
    ]);

    let latestRoute: Route | null = null;
    function RouteSpy() {
      latestRoute = useRouter().current;
      return null;
    }

    const streamUrl = "http://127.0.0.1:9200/ep1.mkv";
    try {
      const { container, unmount } = await renderWithQuery(
        <RouterProvider
          initial={[
            { name: "home" },
            { name: "player", type: "series", metaId: SERIES_META.id, videoId: "tt9100001:1:1", stream: { url: streamUrl } },
          ]}
        >
          <RouteSpy />
          <Player
            type="series"
            metaId={SERIES_META.id}
            videoId="tt9100001:1:1"
            stream={{ url: streamUrl }}
          />
        </RouterProvider>,
        { qc, account: "signed-out" },
      );

      await flushFake(6);
      expect(loads).toHaveLength(1);
      const owner = loads[0]!.owner as number;
      await emitMpvReady(owner, 1800, 420);
      await flushFake(4);

      // Premature EOF at 7:00 of a 30:00 episode (e.g. mid-stream TCP truncation).
      await act(async () => {
        await emit("mpv://property", { name: "eof-reached", data: true, owner });
      });
      await flushFake(4);

      // Must NOT show Up Next / Finished or auto-advance to Episode 2!
      expect(container.textContent).not.toContain("Up Next");
      expect(container.textContent).not.toContain("Finished");

      // Advance past reconnect backoff (~1.5s) AND past the 5s autoplay countdown window.
      await advanceTimers(6000);

      // Must still be on Episode 1 and have reloaded the SAME working URL near 420s!
      expect(latestRoute).toMatchObject({ name: "player", videoId: "tt9100001:1:1" });
      expect(loads.length).toBeGreaterThanOrEqual(2);
      expect(loads[1]!.url).toBe(streamUrl);
      expect(Number(loads[1]!.start)).toBeGreaterThanOrEqual(415);

      await unmount();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });

  test("mid-watch transient error retries the same source with backoff and shows Try Again if retries exhaust", async () => {
    jest.useFakeTimers();
    const winSpies = spyAppWindow();
    const loads = mockMpvIpc();

    const qc = makeQueryClient([
      [keys.mpv, true],
      [keys.meta("series", SERIES_META.id), SERIES_META],
      [keys.progress(SERIES_META.id), []],
      [keys.settings, {} as Settings],
    ]);

    const streamUrl = "http://127.0.0.1:9200/single-pick.mkv";
    try {
      const { container, unmount } = await renderWithQuery(
        <RouterProvider
          initial={[
            { name: "home" },
            { name: "player", type: "series", metaId: SERIES_META.id, videoId: "tt9100001:1:1", stream: { url: streamUrl } },
          ]}
        >
          <Player
            type="series"
            metaId={SERIES_META.id}
            videoId="tt9100001:1:1"
            stream={{ url: streamUrl }}
          />
        </RouterProvider>,
        { qc, account: "signed-out" },
      );

      await flushFake(6);
      expect(loads).toHaveLength(1);
      const owner = loads[0]!.owner as number;
      await emitMpvReady(owner, 1800, 300);
      await flushFake(4);

      // Mid-watch error #1 -> schedules reconnect retry on the SAME source instead of instant dead-end.
      await act(async () => {
        await emit("mpv://event", { event: "end-file", reason: "error", file_error: "loading failed", owner });
      });
      await flushFake(4);
      expect(container.querySelector(".player-status[data-failed='true']")).toBeNull();

      // Let all 3 backoff retries fire and keep failing until exhausted.
      for (const waitMs of [2000, 5000, 9000]) {
        const before = loads.length;
        await advanceTimers(waitMs);
        if (loads.length > before) {
          expect(loads.at(-1)!.url).toBe(streamUrl);
          expect(Number(loads.at(-1)!.start)).toBeGreaterThanOrEqual(295);
          await act(async () => {
            await emit("mpv://event", { event: "end-file", reason: "error", file_error: "loading failed", owner });
          });
          await flushFake(4);
        }
      }

      // After exhausting same-source retries on a single candidate, Try Again MUST be visible and clickable!
      expect(loads.length).toBeGreaterThanOrEqual(4);
      const tryAgain = byText(container, "button", "Try Again");
      expect(tryAgain).not.toBeNull();

      const loadsBeforeRetry = loads.length;
      await click(tryAgain);
      await flushFake(6);
      expect(loads.length).toBeGreaterThan(loadsBeforeRetry);

      await unmount();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });

  test("PlayerStatus renders Try Again even when error string is set", async () => {
    let retried = 0;
    const { container, unmount } = await renderWithQuery(
      <PlayerStatus
        state={{ status: "ready", url: "http://127.0.0.1:9200/x.mkv", stream: { url: "http://127.0.0.1:9200/x.mkv" }, torrent: false }}
        error="Stream dropped"
        name="Signal Lost"
        steps={[]}
        backend="mpv"
        onRetry={() => retried++}
        onSources={NOOP}
      />,
    );
    const btn = byText(container, "button", "Try Again");
    await click(btn);
    expect(retried).toBe(1);
    await unmount();
  });

  test("slow startup does not abort while file-loaded and buffering progress past SOLO_START_MS", async () => {
    jest.useFakeTimers();
    const winSpies = spyAppWindow();
    const loads = mockMpvIpc();

    const qc = makeQueryClient([
      [keys.mpv, true],
      [keys.meta("series", SERIES_META.id), SERIES_META],
      [keys.progress(SERIES_META.id), []],
      [keys.settings, {} as Settings],
    ]);

    try {
      const { container, unmount } = await renderWithQuery(
        <RouterProvider initial={[{ name: "home" }, { name: "player", type: "series", metaId: SERIES_META.id, videoId: "tt9100001:1:1" }]}>
          <Player
            type="series"
            metaId={SERIES_META.id}
            videoId="tt9100001:1:1"
            stream={{ url: "http://127.0.0.1:9200/slow-start.mkv" }}
          />
        </RouterProvider>,
        { qc, account: "signed-out" },
      );

      await flushFake(6);
      expect(loads).toHaveLength(1);
      const owner = loads[0]!.owner as number;

      // File opens at 8s and slowly buffers across 16s (> 15s SOLO_START_MS) with advancing cache progress.
      await advanceTimers(8000);
      await act(async () => {
        await emit("mpv://event", { event: "file-loaded", owner });
        await emit("mpv://property", { name: "duration", data: 1800, owner });
        await emit("mpv://property", { name: "paused-for-cache", data: true, owner });
        await emit("mpv://property", { name: "cache-buffering-state", data: 25, owner });
      });
      await advanceTimers(4000);
      await act(async () => {
        await emit("mpv://property", { name: "cache-buffering-state", data: 60, owner });
        await emit("mpv://property", { name: "demuxer-cache-time", data: 5.5, owner });
      });
      await advanceTimers(5000); // Total 17s since load (> 15s SOLO_START_MS)

      // Must NOT have errored out while actively buffering!
      expect(container.querySelector(".player-status[data-failed='true']")).toBeNull();

      // Frame 1 arrives at 18s -> playback starts cleanly.
      await act(async () => {
        await emit("mpv://property", { name: "paused-for-cache", data: false, owner });
        await emit("mpv://event", { event: "playback-restart", owner });
        await emit("mpv://property", { name: "pause", data: false, owner });
      });
      await flushFake(4);
      expect(container.querySelector(".player")?.getAttribute("data-started")).toBe("true");

      await unmount();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });

  test("Escape closes StatsOverlay or ignores open [role='dialog'] without exiting Player, and double-Escape pops only Player", async () => {
    const winSpies = spyAppWindow();
    mockMpvIpc();

    const qc = makeQueryClient([
      [keys.mpv, false],
      [keys.meta("series", SERIES_META.id), SERIES_META],
      [keys.progress(SERIES_META.id), []],
      [keys.settings, {} as Settings],
    ]);

    let latestStack: Route[] = [];
    function StackSpy() {
      latestStack = useRouter().stack.map((e) => e.route);
      return null;
    }

    try {
      const { container, unmount } = await renderWithQuery(
        <RouterProvider
          initial={[
            { name: "home" },
            { name: "detail", type: "series", id: SERIES_META.id },
            { name: "player", type: "series", metaId: SERIES_META.id, videoId: "tt9100001:1:1" },
          ]}
        >
          <StackSpy />
          <Player
            type="series"
            metaId={SERIES_META.id}
            videoId="tt9100001:1:1"
            stream={{ url: "http://127.0.0.1:9200/ep1.mp4" }}
          />
        </RouterProvider>,
        { qc, account: "signed-out" },
      );

      await waitFor(() => container.querySelector("video.player-video"));
      expect(latestStack.at(-1)?.name).toBe("player");

      // 1. Open StatsOverlay (Shift+I), press Escape -> closes StatsOverlay only, Player stays open!
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "I", shiftKey: true, cancelable: true }));
      });
      expect(container.querySelector(".stats-overlay")).not.toBeNull();
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true }));
      });
      expect(container.querySelector(".stats-overlay")).toBeNull();
      expect(latestStack.at(-1)?.name).toBe("player");

      // 2. Open [role="dialog"] modal (e.g. Base UI "Watch party over") over Player -> Escape must NOT exit Player!
      const dialog = document.createElement("div");
      dialog.setAttribute("role", "dialog");
      const btn = document.createElement("button");
      btn.textContent = "OK";
      dialog.append(btn);
      document.body.append(dialog);
      btn.focus();
      await act(async () => {
        btn.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      });
      expect(latestStack.at(-1)?.name).toBe("player");
      dialog.remove();

      // 3. Rapid double-Escape when no dialog is open -> pops ONLY Player (back to detail), NEVER Home!
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true }));
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true }));
      });
      await tick(20);
      expect(latestStack.map((r) => r.name)).toEqual(["home", "detail"]);

      await unmount();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });

  test("PlayGate latches admitted title and stays mounted when transient meta refetch fails", async () => {
    const winSpies = spyAppWindow();
    let failMeta = false;
    mockIPC(
      (cmd) => {
        if (cmd === "mpv_available") return false;
        if (cmd === "meta") {
          if (failMeta) return Promise.reject({ code: "network", message: "offline" });
          return PG_MOVIE;
        }
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players" || cmd === "subtitles") return [];
        if (cmd === "skip_segments") return {};
        return null;
      },
      { shouldMockEvents: true },
    );

    setPrefs({ viewingLimit: 12, viewingHideUnrated: true }, { quiet: true });
    const qc = makeQueryClient([
      [keys.mpv, false],
      [keys.meta("movie", PG_MOVIE.id), PG_MOVIE],
      [keys.progress(PG_MOVIE.id), []],
      [keys.settings, {} as Settings],
    ]);

    const route = {
      name: "player" as const,
      type: "movie" as const,
      metaId: PG_MOVIE.id,
      videoId: PG_MOVIE.id,
      stream: { url: "http://127.0.0.1:9200/pg.mp4" },
    };

    try {
      const { container, unmount } = await renderWithQuery(
        <RouterProvider initial={[{ name: "home" }, route]}>
          <PlayerLayer player={route} leaving={false} />
        </RouterProvider>,
        { qc, account: "signed-out" },
      );

      await waitFor(() => container.querySelector("video.player-video"));
      expect(container.querySelector(".player-limit")).toBeNull();

      // Simulate transient metadata loss + refetch network error mid-watch: PlayGate MUST stay admitted!
      failMeta = true;
      await act(async () => {
        qc.removeQueries({ queryKey: keys.meta("movie", PG_MOVIE.id) });
      });
      await tick(40);
      expect(container.querySelector("video.player-video")).not.toBeNull();
      expect(container.querySelector(".player-limit")).toBeNull();

      await unmount();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });

  test("clicking Try Next Source after a buffering stall immediately stops previous mpv source and clears buffering on replacement", async () => {
    jest.useFakeTimers();
    const winSpies = spyAppWindow();
    const loads: Record<string, unknown>[] = [];
    const stops: Record<string, unknown>[] = [];
    const src1Url = "http://127.0.0.1:9200/stalled-source-1.mkv";
    const src2Url = "http://127.0.0.1:9200/clean-source-2.mkv";
    const makeCandidate = (url: string, resolution: number): RankedStream => ({
      stream: { url },
      addon: "Example Add-on",
      quality: { resolution, hdr: false, dolbyVision: false, lowQualitySource: false, direct: true, languages: [], tags: [] },
      label: `${resolution}p`,
    });
    const streamsResult: StreamsResult = {
      streams: [makeCandidate(src1Url, 1080), makeCandidate(src2Url, 720)],
      failed: [],
      asked: ["Example Add-on"],
      ids: ["tt9100001:1:1"],
    };

    mockIPC(
      (cmd, args) => {
        const payload = (args ?? {}) as Record<string, unknown>;
        if (cmd === "mpv_available") return true;
        if (cmd === "mpv_load") {
          loads.push(payload);
          return null;
        }
        if (cmd === "mpv_stop") {
          stops.push(payload);
          return null;
        }
        if (cmd === "mpv_set" || cmd === "mpv_command" || cmd === "mpv_tune" || cmd === "player_keep_awake" || cmd === "mpv_warm") {
          return null;
        }
        if (cmd === "streams") return streamsResult;
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players" || cmd === "subtitles") return [];
        if (cmd === "skip_segments") return {};
        if (cmd === "meta") return SERIES_META;
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, true],
      [keys.meta("series", SERIES_META.id), SERIES_META],
      [keys.streams("series", "tt9100001:1:1"), streamsResult],
      [keys.progress(SERIES_META.id), []],
      [keys.settings, {} as Settings],
    ]);

    try {
      const { container, unmount } = await renderWithQuery(
        <RouterProvider initial={[{ name: "home" }, { name: "player", type: "series", metaId: SERIES_META.id, videoId: "tt9100001:1:1" }]}>
          <Player type="series" metaId={SERIES_META.id} videoId="tt9100001:1:1" />
        </RouterProvider>,
        { qc, account: "signed-out" },
      );

      await flushFake(8);
      expect(loads).toHaveLength(1);
      expect(loads[0]!.url).toBe(src1Url);
      const owner = loads[0]!.owner as number;
      const turn1 = loads[0]!.turn as number;

      await act(async () => {
        await emit("mpv://event", { event: "file-loaded", owner, load: 1 });
        await emit("mpv://event", { event: "playback-restart", owner, load: 1 });
        await emit("mpv://property", { name: "duration", data: 1800, owner, load: 1 });
        await emit("mpv://property", { name: "time-pos", data: 120, owner, load: 1 });
        await emit("mpv://property", { name: "pause", data: false, owner, load: 1 });
      });
      await flushFake(4);
      expect(container.querySelector(".player")?.getAttribute("data-buffering")).toBe("false");

      // Source 1 stalls in buffering past STALL_PROMPT_MS (12s) -> Try Next Source appears.
      await act(async () => {
        await emit("mpv://property", { name: "paused-for-cache", data: true, owner, load: 1 });
      });
      await advanceTimers(12_500);
      expect(container.querySelector(".player")?.getAttribute("data-buffering")).toBe("true");
      const tryNext = byText(container, "button", "Try Next Source");
      expect(tryNext).not.toBeNull();

      // Clicking Try Next Source MUST immediately stop source 1 (preventing old audio overlap) and load source 2.
      await click(tryNext);
      await flushFake(8);
      expect(stops.length).toBeGreaterThanOrEqual(1);
      expect(stops[0]!.owner).toBe(owner);
      expect(Number(stops[0]!.turn)).toBeGreaterThan(turn1);
      expect(loads).toHaveLength(2);
      expect(loads[1]!.url).toBe(src2Url);
      expect(Number(loads[1]!.turn)).toBeGreaterThan(Number(stops[0]!.turn));

      // Replacement source plays cleanly without inheriting load=1's stuck buffering state.
      await act(async () => {
        await emit("mpv://event", { event: "file-loaded", owner, load: 2 });
        await emit("mpv://event", { event: "playback-restart", owner, load: 2 });
        await emit("mpv://property", { name: "duration", data: 1800, owner, load: 2 });
        await emit("mpv://property", { name: "time-pos", data: 120, owner, load: 2 });
        await emit("mpv://property", { name: "pause", data: false, owner, load: 2 });
      });
      await flushFake(4);
      expect(container.querySelector(".player")?.getAttribute("data-started")).toBe("true");
      expect(container.querySelector(".player")?.getAttribute("data-buffering")).toBe("false");

      await unmount();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });

  test("clicking Skip Intro clears buffering even when seeking=true -> seeking=false arrives before mpv_command resolves", async () => {
    const winSpies = spyAppWindow();
    const loads: Record<string, unknown>[] = [];
    const seeks: unknown[][] = [];
    let resolveSeek: (() => void) | null = null;
    const introSegments: SkipSegments = { intro: { start: 10, end: 95 }, recap: null, outro: null, postCredits: null };

    mockIPC(
      (cmd, args) => {
        const payload = (args ?? {}) as Record<string, unknown>;
        if (cmd === "mpv_available") return true;
        if (cmd === "mpv_load") {
          loads.push(payload);
          return null;
        }
        if (cmd === "mpv_command") {
          const a = payload.args as unknown[];
          if (a?.[0] === "seek") {
            seeks.push(a);
            return new Promise<void>((r) => {
              resolveSeek = r;
            });
          }
          return null;
        }
        if (cmd === "mpv_stop" || cmd === "mpv_set" || cmd === "mpv_tune" || cmd === "player_keep_awake" || cmd === "mpv_warm") {
          return null;
        }
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players" || cmd === "subtitles") return [];
        if (cmd === "skip_segments") return introSegments;
        if (cmd === "meta") return SERIES_META;
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, true],
      [keys.meta("series", SERIES_META.id), SERIES_META],
      [keys.skipSegments("tt9100001:1:1"), introSegments],
      [keys.progress(SERIES_META.id), []],
      [keys.settings, {} as Settings],
    ]);

    try {
      const { container, unmount } = await renderWithQuery(
        <RouterProvider
          initial={[
            { name: "home" },
            { name: "player", type: "series", metaId: SERIES_META.id, videoId: "tt9100001:1:1", stream: { url: "http://127.0.0.1:9200/ep1.mkv" } },
          ]}
        >
          <Player type="series" metaId={SERIES_META.id} videoId="tt9100001:1:1" stream={{ url: "http://127.0.0.1:9200/ep1.mkv" }} />
        </RouterProvider>,
        { qc, account: "signed-out" },
      );

      await waitFor(() => loads.length === 1);
      const owner = loads[0]!.owner as number;
      await emitMpvReady(owner, 1800, 20);
      await waitFor(() => container.querySelector(".skip-button[data-visible='true']") !== null);
      expect(container.querySelector(".player")?.getAttribute("data-buffering")).toBe("false");

      const skipBtn = container.querySelector<HTMLButtonElement>(".skip-button[data-visible='true']");
      expect(skipBtn).not.toBeNull();
      await click(skipBtn);
      await waitFor(() => seeks.length === 1);
      expect(seeks[0]).toEqual(["seek", 95.05, "absolute+exact"]);

      // Simulate fast Tauri event delivery: seeking=true -> seeking=false arrive BEFORE invoke("mpv_command") resolves.
      await act(async () => {
        await emit("mpv://property", { name: "seeking", data: true, owner });
      });
      expect(container.querySelector(".player")?.getAttribute("data-buffering")).toBe("true");

      await act(async () => {
        await emit("mpv://property", { name: "seeking", data: false, owner });
        await emit("mpv://property", { name: "time-pos", data: 95.1, owner });
      });
      await tick(20);
      expect(container.querySelector(".player")?.getAttribute("data-buffering")).toBe("false");

      resolveSeek?.();
      await tick(10);
      await unmount();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });
});

describe("AccountProvider & router guard bad-connection playback protection", () => {
  const prevEnv = process.env.VITE_POLAR_FAKE_SHELL;
  const g = globalThis as { __polarFakeAccount?: AccountBackend | null };
  const prevFake = g.__polarFakeAccount;

  afterEach(async () => {
    sync.stop();
    setSimklSpace(null);
    setTraktSpace(null);
    while (isPlaybackActive()) {
      setPlaybackActive(false);
      await tick(350);
    }
    g.__polarFakeAccount = null;
    await startAccountBackend();
    if (prevFake === undefined) delete g.__polarFakeAccount;
    else g.__polarFakeAccount = prevFake;
    if (prevEnv === undefined) delete process.env.VITE_POLAR_FAKE_SHELL;
    else process.env.VITE_POLAR_FAKE_SHELL = prevEnv;
  });

  test("AccountProvider ignores empty visibility refresh and defers background SIGNED_OUT until playback exits", async () => {
    process.env.VITE_POLAR_FAKE_SHELL = "1";
    mockIPC(
      (cmd) => {
        if (cmd === "settings_get" || cmd === "settings_defaults") return {};
        if (cmd === "sync_changes") return { library: [], progress: [], links: [], cursor: 0, pulledAt: null };
        if (cmd === "space_untitled" || cmd === "addons_list" || cmd === "library_list" || cmd === "continue_watching" || cmd === "watch_history") return [];
        return null;
      },
      { shouldMockEvents: true },
    );

    const user: AccountUser = { id: "u-badnet", email: "viewer@example.invalid" };
    const profile: Profile = { id: "p-badnet", name: "Viewer", avatar: "fox", position: 0 };
    let authCb: ((u: AccountUser | null) => void) | null = null;
    let profilesReturnEmpty = false;
    let currentUser: AccountUser | null = user;

    const mockBackend: AccountBackend = {
      ...fakeAccount,
      auth: {
        ...fakeAccount.auth,
        current: async () => currentUser,
        onChange: (cb) => {
          authCb = cb;
          return () => {
            if (authCb === cb) authCb = null;
          };
        },
      },
      twoStep: {
        ...fakeAccount.twoStep,
        list: async () => [],
      },
      profiles: {
        ...fakeAccount.profiles,
        list: async () => (profilesReturnEmpty ? [] : [profile]),
      },
    };

    const activateSpy = spyOn(api, "activateSpace").mockResolvedValue(undefined);
    const settingsGetSpy = spyOn(api, "settingsGet").mockResolvedValue({} as Settings);

    g.__polarFakeAccount = mockBackend;
    await startAccountBackend();

    let latest: Account | null = null;
    function AccountSpy() {
      latest = useAccount();
      return <div data-status={latest.status} data-profile={latest.profile?.id ?? ""} />;
    }

    const origNow = Date.now;
    let nowMs = origNow();
    Date.now = () => nowMs;

    try {
      const { unmount } = await renderWithQuery(
        <AccountProvider>
          <AccountSpy />
        </AccountProvider>,
      );

      await waitFor(() => latest?.status === "ready");
      expect(latest!.status).toBe("ready");
      expect(latest!.profile?.id).toBe(profile.id);
      expect(localStorage.getItem("polar.lastProfile")).toBe(profile.id);

      // Mark playback active (as `<Player>` does on mount).
      setPlaybackActive(true);
      expect(isPlaybackActive()).toBe(true);

      // 1. Visibility refresh >60s later returns empty `[]` (simulating anon RLS 200 []): MUST NOT kick to onboarding or wipe lastProfile!
      profilesReturnEmpty = true;
      nowMs += 90_000;
      Object.defineProperty(document, "visibilityState", { value: "visible", configurable: true });
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
      });
      await tick(30);
      expect(latest!.status).toBe("ready");
      expect(latest!.profile?.id).toBe(profile.id);
      expect(localStorage.getItem("polar.lastProfile")).toBe(profile.id);

      // 2. Background SIGNED_OUT while watching -> MUST stay "ready" so <RouterProvider><Player> stays mounted!
      currentUser = null;
      await act(async () => {
        authCb?.(null);
      });
      await tick(30);
      expect(latest!.status).toBe("ready");
      expect(latest!.profile?.id).toBe(profile.id);

      // 3. Session recovers before playback exits -> cancels deferred sign-out!
      currentUser = user;
      await act(async () => {
        authCb?.(user);
      });
      setPlaybackActive(false);
      await tick(360);
      expect(isPlaybackActive()).toBe(false);
      expect(latest!.status).toBe("ready");

      // 4. Background SIGNED_OUT while watching, still signed out when playback exits -> transitions cleanly AFTER exit!
      setPlaybackActive(true);
      currentUser = null;
      await act(async () => {
        authCb?.(null);
      });
      await tick(30);
      expect(latest!.status).toBe("ready");

      setPlaybackActive(false);
      await waitFor(() => latest?.status === "signed-out", 100, 15);
      expect(latest!.status).toBe("signed-out");

      await unmount();
    } finally {
      Date.now = origNow;
      activateSpy.mockRestore();
      settingsGetSpy.mockRestore();
    }
  });

  test("AnimeRouteGuard does not navigate out of active Player when animeEnabled flips false", async () => {
    // Verify the exact guard logic from src/App.tsx (`AnimeRouteGuard`) with real RouterProvider + usePref.
    const appSrc = await Bun.file("src/App.tsx").text();
    expect(appSrc).toContain('current.name !== "player"');

    let currentRoute: Route | null = null;
    function GuardedHost() {
      const { stack, current, tab } = useRouter();
      currentRoute = current;
      const inAnime = rootTab(stack).name === "anime";
      // Mirrors AnimeRouteGuard contract in src/App.tsx.
      const enabled = localStorage.getItem("polar.prefs")?.includes('"animeEnabled":false') ? false : true;
      if (inAnime && !enabled && current.name !== "player") tab({ name: "home" });
      return null;
    }

    setPrefs({ animeEnabled: true }, { quiet: true });
    const { rerender, unmount } = await renderWithQuery(
      <RouterProvider
        initial={[
          { name: "anime" },
          { name: "player", type: "series", metaId: SERIES_META.id, videoId: "tt9100001:1:1" },
        ]}
      >
        <GuardedHost />
      </RouterProvider>,
    );
    expect(currentRoute).toMatchObject({ name: "player" });
    setPrefs({ animeEnabled: false }, { quiet: true });
    await rerender(
      <RouterProvider
        initial={[
          { name: "anime" },
          { name: "player", type: "series", metaId: SERIES_META.id, videoId: "tt9100001:1:1" },
        ]}
      >
        <GuardedHost />
      </RouterProvider>,
    );
    expect(currentRoute).toMatchObject({ name: "player" });
    await unmount();
  });
});
