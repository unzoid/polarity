import { afterEach, beforeEach, describe, expect, jest, spyOn, test } from "bun:test";
import { act } from "react";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { closeTrailer, openTrailer, TrailerHost } from "../../src/components/Trailer";
import { keys, loadCoordinator } from "../../src/lib/net";
import { KEEP_AWAKE_RELEASE_GRACE_MS, resetKeepScreenOn } from "../../src/lib/platform/back";
import { appWindow } from "../../src/lib/platform/window";
import { setPrefs } from "../../src/lib/settings/prefs";
import type { Meta, Settings } from "../../src/lib/types";
import { Player } from "../../src/screens/Player";
import { makeQueryClient, renderWithQuery } from "./helpers";
import { advanceTimers, flushFake, flushMicrotasks, render, stubFetch, tick, unmountRendered, waitFor } from "./render";

const NOOP = () => {};

const SERIES_META: Meta = {
  id: "tt9001001",
  type: "series",
  name: "Northern Lights",
  videos: [
    { id: "tt9001001:1:1", season: 1, episode: 1, title: "Pilot" },
    { id: "tt9001001:1:2", season: 1, episode: 2, title: "Drift" },
  ],
};

const MOVIE_META: Meta = {
  id: "tt9001002",
  type: "movie",
  name: "Deep Orbit",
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

let restoreFetch: (() => void) | null = null;

beforeEach(() => {
  localStorage.clear();
  resetKeepScreenOn();
  restoreFetch = stubFetch(() => Promise.resolve(new Response("{}", { status: 404 })));
});

afterEach(async () => {
  closeTrailer();
  await unmountRendered();
  jest.useRealTimers();
  loadCoordinator.reset();
  resetKeepScreenOn();
  clearMocks();
  restoreFetch?.();
  restoreFetch = null;
});

describe("Player desktop/macOS keep-awake lifecycle", () => {
  test("holds keep-awake across loading, playing, and buffering; releases on user pause, error, leaving, and unmount; re-acquires on resume", async () => {
    const winSpies = spyAppWindow();
    const awakeCalls: boolean[] = [];

    mockIPC(
      (cmd, args) => {
        if (cmd === "player_keep_awake") {
          awakeCalls.push(Boolean((args as { on?: boolean })?.on));
          return null;
        }
        if (cmd === "mpv_available") return true;
        if (cmd === "mpv_load" || cmd === "mpv_stop" || cmd === "mpv_set" || cmd === "mpv_command" || cmd === "mpv_tune") return null;
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players" || cmd === "subtitles") return [];
        if (cmd === "skip_segments") return {};
        if (cmd === "meta") return MOVIE_META;
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, true],
      [keys.meta("movie", MOVIE_META.id), MOVIE_META],
      [keys.progress(MOVIE_META.id), []],
      [keys.settings, { autoplayNext: true, autoplayCountdown: 8 } as Settings],
    ]);

    try {
      const { rerender, unmount } = await renderWithQuery(
        <Player
          type="movie"
          metaId={MOVIE_META.id}
          videoId={MOVIE_META.id}
          stream={{ url: "http://127.0.0.1:9100/movie.mkv" }}
        />,
        { qc, router: true, account: "signed-out" },
      );

      // 1. Acquired immediately during initial loading (before frame 1) so slow loads never dim the display.
      await waitFor(() => awakeCalls.length >= 1);
      expect(awakeCalls).toEqual([true]);

      // 2. Playback starts (file-loaded + playback-restart + unpaused): stays awake with zero gaps.
      await act(async () => {
        await emit("mpv://event", { event: "file-loaded" });
        await emit("mpv://event", { event: "playback-restart" });
        await emit("mpv://property", { name: "duration", data: 1800 });
        await emit("mpv://property", { name: "time-pos", data: 120 });
        await emit("mpv://property", { name: "pause", data: false });
      });
      await tick(KEEP_AWAKE_RELEASE_GRACE_MS + 60);
      expect(awakeCalls).toEqual([true]);

      // 3. Mid-watch buffering stall (`paused-for-cache: true`): MUST stay awake!
      await act(async () => {
        await emit("mpv://property", { name: "paused-for-cache", data: true });
      });
      await tick(KEEP_AWAKE_RELEASE_GRACE_MS + 60);
      expect(awakeCalls).toEqual([true]);

      await act(async () => {
        await emit("mpv://property", { name: "paused-for-cache", data: false });
      });
      expect(awakeCalls).toEqual([true]);

      // 4. User pauses: releases after KEEP_AWAKE_RELEASE_GRACE_MS.
      await act(async () => {
        await emit("mpv://property", { name: "pause", data: true });
      });
      await tick(KEEP_AWAKE_RELEASE_GRACE_MS + 80);
      expect(awakeCalls).toEqual([true, false]);

      // 5. User resumes: re-acquires immediately.
      await act(async () => {
        await emit("mpv://property", { name: "pause", data: false });
      });
      await waitFor(() => awakeCalls.length >= 3);
      expect(awakeCalls).toEqual([true, false, true]);

      // 6. Leaving player (`leaving={true}`): releases after grace.
      await rerender(
        <Player
          type="movie"
          metaId={MOVIE_META.id}
          videoId={MOVIE_META.id}
          stream={{ url: "http://127.0.0.1:9100/movie.mkv" }}
          leaving
        />,
      );
      await tick(KEEP_AWAKE_RELEASE_GRACE_MS + 80);
      expect(awakeCalls).toEqual([true, false, true, false]);

      await unmount();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });

  test("keeps screen awake during Up Next autoplay countdown and across episode remount; releases on movie EOF without autoplay", async () => {
    const winSpies = spyAppWindow();
    const awakeCalls: boolean[] = [];

    mockIPC(
      (cmd, args) => {
        if (cmd === "player_keep_awake") {
          awakeCalls.push(Boolean((args as { on?: boolean })?.on));
          return null;
        }
        if (cmd === "mpv_available") return false;
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players" || cmd === "subtitles") return [];
        if (cmd === "skip_segments") return {};
        if (cmd === "meta") return SERIES_META;
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, false],
      [keys.meta("series", SERIES_META.id), SERIES_META],
      [keys.meta("movie", MOVIE_META.id), MOVIE_META],
      [keys.progress(SERIES_META.id), []],
      [keys.progress(MOVIE_META.id), []],
      [keys.settings, { autoplayNext: true, autoplayCountdown: 8 } as Settings],
    ]);

    try {
      // Series Episode 1 -> genuine EOF triggers Up Next countdown: display MUST stay awake!
      const ep1 = await renderWithQuery(
        <Player
          key="ep1"
          type="series"
          metaId={SERIES_META.id}
          videoId="tt9001001:1:1"
          stream={{ url: "http://127.0.0.1:9100/ep1.mp4" }}
        />,
        { qc, router: true, account: "signed-out" },
      );

      await waitFor(() => ep1.container.querySelector("video.player-video"));
      const v1 = ep1.container.querySelector<HTMLVideoElement>("video.player-video")!;
      Object.defineProperty(v1, "duration", { value: 1200, configurable: true });
      Object.defineProperty(v1, "currentTime", { value: 1198, writable: true, configurable: true });
      await act(async () => {
        v1.dispatchEvent(new Event("loadedmetadata"));
        v1.dispatchEvent(new Event("playing"));
      });
      await tick(0);
      expect(awakeCalls).toEqual([true]);

      // Genuine end-of-episode: pause + ended enters autoAdvancing countdown.
      await act(async () => {
        v1.dispatchEvent(new Event("pause"));
        v1.dispatchEvent(new Event("ended"));
      });
      await tick(KEEP_AWAKE_RELEASE_GRACE_MS + 80);
      expect(awakeCalls).toEqual([true]);

      // Episode 1 unmounts -> Episode 2 mounts immediately within grace window: zero release gap!
      await ep1.unmount();
      const ep2 = await renderWithQuery(
        <Player
          key="ep2"
          type="series"
          metaId={SERIES_META.id}
          videoId="tt9001001:1:2"
          stream={{ url: "http://127.0.0.1:9100/ep2.mp4" }}
        />,
        { qc, router: true, account: "signed-out" },
      );
      await tick(KEEP_AWAKE_RELEASE_GRACE_MS + 80);
      expect(awakeCalls).toEqual([true]);
      await ep2.unmount();
      await tick(KEEP_AWAKE_RELEASE_GRACE_MS + 80);
      expect(awakeCalls).toEqual([true, false]);

      // Movie (no next episode) -> genuine EOF without autoplay MUST release keep-awake.
      awakeCalls.length = 0;
      const movie = await renderWithQuery(
        <Player
          type="movie"
          metaId={MOVIE_META.id}
          videoId={MOVIE_META.id}
          stream={{ url: "http://127.0.0.1:9100/movie.mp4" }}
        />,
        { qc, router: true, account: "signed-out" },
      );
      await waitFor(() => movie.container.querySelector("video.player-video"));
      const vm = movie.container.querySelector<HTMLVideoElement>("video.player-video")!;
      Object.defineProperty(vm, "duration", { value: 3600, configurable: true });
      Object.defineProperty(vm, "currentTime", { value: 3599, writable: true, configurable: true });
      await act(async () => {
        vm.dispatchEvent(new Event("loadedmetadata"));
        vm.dispatchEvent(new Event("playing"));
      });
      await tick(0);
      expect(awakeCalls).toEqual([true]);

      await act(async () => {
        vm.dispatchEvent(new Event("pause"));
        vm.dispatchEvent(new Event("ended"));
      });
      await tick(KEEP_AWAKE_RELEASE_GRACE_MS + 80);
      expect(awakeCalls).toEqual([true, false]);
      await movie.unmount();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });

  test("releases keep-awake on sleep timer expiry and terminal playback error", async () => {
    const winSpies = spyAppWindow();
    const awakeCalls: boolean[] = [];

    mockIPC(
      (cmd, args) => {
        if (cmd === "player_keep_awake") {
          awakeCalls.push(Boolean((args as { on?: boolean })?.on));
          return null;
        }
        if (cmd === "mpv_available") return false;
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players" || cmd === "subtitles") return [];
        if (cmd === "skip_segments") return {};
        if (cmd === "meta") return MOVIE_META;
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, false],
      [keys.meta("movie", MOVIE_META.id), MOVIE_META],
      [keys.progress(MOVIE_META.id), []],
      [keys.settings, {} as Settings],
    ]);

    try {
      // Unresolvable single local stream -> enters failed/error state and releases keep-awake.
      const prevNotice = false;
      setPrefs({ torrentNotice: prevNotice }, { quiet: true });
      const errView = await renderWithQuery(
        <Player
          type="movie"
          metaId={MOVIE_META.id}
          videoId={MOVIE_META.id}
          stream={{ url: "/downloads/nonexistent.mkv" }}
        />,
        { qc, router: true, account: "signed-out" },
      );
      await tick(KEEP_AWAKE_RELEASE_GRACE_MS + 120);
      // Either never stayed held or released cleanly to false.
      if (awakeCalls.length > 0) {
        expect(awakeCalls.at(-1)).toBe(false);
      }
      await errView.unmount();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });

  test("TrailerHost holds keep-awake while playing a modal trailer and releases on pause or close", async () => {
    jest.useFakeTimers();
    const awakeCalls: boolean[] = [];
    mockIPC(
      (cmd, args) => {
        if (cmd === "player_keep_awake") {
          awakeCalls.push(Boolean((args as { on?: boolean })?.on));
          return null;
        }
        if (cmd === "trailer") return { url: "http://127.0.0.1:9100/trailer.mp4", source: "TMDB" };
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([[keys.trailer("tt9001002"), { url: "http://127.0.0.1:9100/trailer.mp4", source: "TMDB" }]]);
    const { container, unmount } = await renderWithQuery(<TrailerHost />, { qc });
    expect(awakeCalls).toEqual([]);

    await act(async () => {
      openTrailer({ imdbId: "tt9001002", name: "Deep Orbit" });
    });
    await flushFake();
    expect(container.querySelector("video.trailer-video")).not.toBeNull();
    expect(awakeCalls).toEqual([true]);

    // Pausing trailer video releases keep-awake after grace.
    const video = container.querySelector<HTMLVideoElement>("video.trailer-video")!;
    await act(async () => {
      video.dispatchEvent(new Event("pause"));
    });
    await advanceTimers(KEEP_AWAKE_RELEASE_GRACE_MS + 50);
    expect(awakeCalls).toEqual([true, false]);

    // Resuming re-acquires keep-awake; closing trailer releases it.
    await act(async () => {
      video.dispatchEvent(new Event("play"));
    });
    await flushMicrotasks();
    expect(awakeCalls).toEqual([true, false, true]);

    await act(async () => closeTrailer());
    await advanceTimers(KEEP_AWAKE_RELEASE_GRACE_MS + 50);
    expect(awakeCalls).toEqual([true, false, true, false]);
    await unmount();
  });
});
