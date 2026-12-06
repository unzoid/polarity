import { afterEach, describe, expect, jest, spyOn, test } from "bun:test";
import { act, StrictMode } from "react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { PARTIAL_GRACE_MS, useSource } from "../../src/components/player/useSource";
import { SourceFilterBar } from "../../src/components/SourceFilters";
import { StreamResultsBody, useSourcesController } from "../../src/components/shared/sources";
import { api, clearInFlightStreams } from "../../src/lib/api";
import { keys, loadCoordinator } from "../../src/lib/net";
import { forgetPlayerSourceChoices, useSourceFilters, type SourceFilters } from "../../src/lib/playback/sources";
import { getPrefs, setPrefs } from "../../src/lib/settings";
import type { RankedStream, Readiness, Settings, StreamsResult } from "../../src/lib/types";
import { makeQueryClient, renderWithQuery } from "./helpers";
import { advanceTimers, flushMicrotasks, stubTauriInvoke, tick, waitFor } from "./render";

const NOOP = () => {};

const makeStream = (
  label: string,
  opts: {
    url?: string;
    infoHash?: string;
    fileIdx?: number;
    externalUrl?: string;
    filename?: string;
    addon?: string;
    resolution?: number;
    dv?: boolean;
    hdr?: boolean;
    otherEpisode?: boolean;
  } = {},
): RankedStream => ({
  stream: {
    ...(opts.infoHash
      ? { infoHash: opts.infoHash, fileIdx: opts.fileIdx ?? 0 }
      : opts.externalUrl
        ? { externalUrl: opts.externalUrl }
        : { url: opts.url ?? `https://media.example.invalid/${label}.mkv` }),
    ...(opts.filename ? { behaviorHints: { filename: opts.filename } } : {}),
  },
  addon: opts.addon ?? "Example Addon",
  quality: {
    resolution: opts.resolution ?? 1080,
    hdr: !!opts.hdr,
    dolbyVision: !!opts.dv,
    lowQualitySource: false,
    direct: !opts.infoHash && !opts.externalUrl,
    languages: [],
    tags: [],
  },
  label,
  otherEpisode: opts.otherEpisode,
});

afterEach(() => {
  jest.useRealTimers();
  forgetPlayerSourceChoices();
  clearInFlightStreams();
  loadCoordinator.reset();
});

describe("frontend source reliability & speed regression suite", () => {
  test("Bug #1: partial-to-full candidate merge does NOT call torrentClose or restart active torrent playback", async () => {
    const prevNotice = getPrefs().torrentNotice;
    setPrefs({ torrentNotice: false });
    const qc = makeQueryClient([[keys.settings, { sourceSort: "best" } as Settings]]);
    const t1 = makeStream("fast-torrent", { infoHash: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", resolution: 1080 });
    const t2 = makeStream("late-backup", { url: "https://media.example.invalid/late-backup.mkv", resolution: 720 });

    let resolveFull!: (v: StreamsResult) => void;
    let openCount = 0;
    let closeCount = 0;
    const streamsSpy = spyOn(api, "streams").mockImplementation((_ty, _vid, onPartial) => {
      setTimeout(() => onPartial?.({ streams: [t1], failed: [], waiting: ["SlowAddon"] }), 5);
      return new Promise<StreamsResult>((r) => (resolveFull = r));
    });
    const openSpy = spyOn(api, "torrentOpen").mockImplementation(async () => {
      openCount++;
      return { url: "http://127.0.0.1:9001/live-torrent.mkv" };
    });
    const closeSpy = spyOn(api, "torrentClose").mockImplementation(async () => {
      closeCount++;
    });
    mockIPC((cmd) => {
      if (cmd === "progress_for" || cmd === "downloads_list") return [];
      if (cmd === "meta") return { id: "tt0081001", type: "series", name: "Silver Harbor", videos: [] };
      return null;
    }, { shouldMockEvents: true });

    jest.useFakeTimers();
    try {
      let state: ReturnType<typeof useSource>["state"] | undefined;
      let readyRef: ReturnType<typeof useSource>["state"] | undefined;
      const Probe = () => {
        state = useSource("series", "tt0081001", "tt0081001:1:1", undefined, undefined, NOOP).state;
        return null;
      };
      const { unmount } = await renderWithQuery(<Probe />, { qc });
      await advanceTimers(5);
      await advanceTimers(PARTIAL_GRACE_MS + 80);
      expect(state).toMatchObject({ status: "ready", url: "http://127.0.0.1:9001/live-torrent.mkv" });
      expect(openCount).toBe(1);
      expect(closeCount).toBe(0);
      readyRef = state;

      // Full answer arrives with additional failover candidate: active torrent MUST NOT close or restart!
      await act(async () => {
        resolveFull({ streams: [t1, t2], failed: [] });
      });
      await flushMicrotasks();
      expect(openCount).toBe(1);
      expect(closeCount).toBe(0);
      expect(state).toBe(readyRef);

      await unmount();
      // Only on real unmount does torrentClose run.
      expect(closeCount).toBe(1);
    } finally {
      setPrefs({ torrentNotice: prevNotice });
      streamsSpy.mockRestore();
      openSpy.mockRestore();
      closeSpy.mockRestore();
      clearMocks();
    }
  });

  test("Bug #2: StrictMode double-mount cleans up partialTimer ref so partial fast-start still triggers", async () => {
    const qc = makeQueryClient([
      [keys.settings, { sourceSort: "best" } as Settings],
      [keys.streamsPartial("series", "tt0082001:1:1"), { streams: [makeStream("partial-strict", { url: "https://media.example.invalid/strict.mkv" })], failed: [], waiting: ["Slow"] }],
    ]);
    let resolveFull!: (v: StreamsResult) => void;
    const streamsSpy = spyOn(api, "streams").mockImplementation(() => new Promise<StreamsResult>((r) => (resolveFull = r)));
    const restore = stubTauriInvoke(async (cmd) => {
      if (cmd === "progress_for" || cmd === "downloads_list") return [];
      if (cmd === "meta") return { id: "tt0082001", type: "series", name: "Strict Show", videos: [] };
      return null;
    });

    jest.useFakeTimers();
    try {
      let state: ReturnType<typeof useSource>["state"] | undefined;
      const Probe = () => {
        state = useSource("series", "tt0082001", "tt0082001:1:1", undefined, undefined, NOOP).state;
        return null;
      };
      const { unmount } = await renderWithQuery(
        <StrictMode>
          <Probe />
        </StrictMode>,
        { qc },
      );
      await flushMicrotasks();
      await advanceTimers(PARTIAL_GRACE_MS + 100);
      expect(state).toMatchObject({ status: "ready", url: "https://media.example.invalid/strict.mkv" });
      await unmount();
      resolveFull({ streams: [], failed: [] });
    } finally {
      streamsSpy.mockRestore();
      restore();
    }
  });

  test("Bug #4: useSourcesController retry clears stale empty result, shows partial streams while fetching, and passes bypassCache", async () => {
    const qc = makeQueryClient();
    const bypassCalls: boolean[] = [];
    let callNum = 0;
    let emitPartial!: (p: StreamsResult) => void;
    let resolveSecond!: (v: StreamsResult) => void;

    const streamsSpy = spyOn(api, "streams").mockImplementation((_ty, _vid, onPartial, opts) => {
      callNum++;
      bypassCalls.push(!!opts?.bypassCache);
      if (callNum === 1) return Promise.resolve({ streams: [], failed: ["SlowAddon"] });
      emitPartial = (p) => onPartial?.(p);
      return new Promise<StreamsResult>((r) => (resolveSecond = r));
    });
    const restore = stubTauriInvoke(async (cmd) => {
      if (cmd === "meta") return { id: "tt0083001", type: "movie", name: "Retry Film", videos: [] };
      return null;
    });

    try {
      let ctrl!: ReturnType<typeof useSourcesController>;
      const Probe = () => {
        ctrl = useSourcesController({ type: "movie", videoId: "tt0083001", onPick: NOOP });
        return null;
      };
      const { unmount } = await renderWithQuery(<Probe />, { qc });
      await waitFor(() => !ctrl.isLoading);
      expect(ctrl.isLoading).toBe(false);
      expect(ctrl.data?.streams).toHaveLength(0);
      expect(bypassCalls).toEqual([false]);

      // Trigger retry: stale empty data is cleared immediately -> isLoading becomes true and bypassCache is passed.
      await act(async () => {
        ctrl.retry();
      });
      await waitFor(() => bypassCalls.length === 2 && ctrl.isLoading);
      expect(bypassCalls).toEqual([false, true]);
      expect(ctrl.isLoading).toBe(true);
      expect(ctrl.data).toBeUndefined();

      // Partial arrives while refetch is still in flight -> immediately displayed!
      const fast = makeStream("fast-retry", { url: "https://media.example.invalid/fast-retry.mkv" });
      await act(async () => {
        emitPartial({ streams: [fast], failed: [], waiting: ["SlowAddon"] });
      });
      await waitFor(() => ctrl.data?.streams.length === 1);
      expect(ctrl.isLoading).toBe(false);
      expect(ctrl.data?.streams).toHaveLength(1);

      await act(async () => {
        resolveSecond({ streams: [fast], failed: [] });
      });
      await tick(0);
      expect(ctrl.data?.streams).toHaveLength(1);
      await unmount();
    } finally {
      streamsSpy.mockRestore();
      restore();
    }
  });

  test("Bug #7: defaultFilter excludes otherEpisode and wrongTitles so valid sources are never auto-hidden", async () => {
    const valid = makeStream("valid-1080", { filename: "Silver.Harbor.S01E05.1080p.WEB-DL.mkv", dv: false });
    const otherEpDv = makeStream("other-ep-dv", { filename: "Silver.Harbor.S01E06.2160p.DV.mkv", dv: true, otherEpisode: true });
    const wrongTitleDv = makeStream("wrong-title-dv", { filename: "COBALT.S01E05.2160p.DV.mkv", dv: true });
    const settings = { sourceAutoTags: ["dv"], sourceFiltersHide: true } as Settings;

    let f!: SourceFilters;
    const Probe = () => {
      f = useSourceFilters([otherEpDv, wrongTitleDv, valid], settings, undefined, null, null, "en", {
        names: ["Silver Harbor"],
        originalLanguage: "en",
        isSeries: true,
      });
      return null;
    };
    const { unmount } = await renderWithQuery(<Probe />);
    await tick(0);
    expect(f.filter.tags).toEqual([]);
    expect(f.matched).toBe(1);
    expect(f.view[0]?.r).toBe(valid);
    await unmount();
  });

  test("O15: useSource fires immediate readiness check on top direct partial and fast-starts before PARTIAL_GRACE_MS", async () => {
    const qc = makeQueryClient([[keys.settings, { sourceSort: "best" } as Settings]]);
    const fastUrl = "https://media-early-ready.example.invalid/instant.mkv";
    const fast = makeStream("instant-1080", { url: fastUrl, resolution: 1080 });
    let resolveFull!: (v: StreamsResult) => void;
    const streamsSpy = spyOn(api, "streams").mockImplementation((_ty, _vid, onPartial) => {
      setTimeout(() => onPartial?.({ streams: [fast], failed: [], waiting: ["SlowAddon"] }), 5);
      return new Promise<StreamsResult>((r) => (resolveFull = r));
    });
    const readySpy = spyOn(api, "streamReady").mockImplementation(async (): Promise<Readiness> => ({ state: "ready", ms: 25 }));
    const restore = stubTauriInvoke(async (cmd) => {
      if (cmd === "progress_for" || cmd === "downloads_list") return [];
      if (cmd === "meta") return { id: "tt0085001", type: "series", name: "Instant Show", videos: [] };
      return null;
    });

    jest.useFakeTimers();
    try {
      let state: ReturnType<typeof useSource>["state"] | undefined;
      const Probe = () => {
        state = useSource("series", "tt0085001", "tt0085001:1:1", undefined, undefined, NOOP).state;
        return null;
      };
      const { unmount } = await renderWithQuery(<Probe />, { qc });
      // Must be ready well before PARTIAL_GRACE_MS (700ms)!
      await advanceTimers(120);
      expect(readySpy).toHaveBeenCalled();
      expect(state).toMatchObject({ status: "ready", url: fastUrl });
      await unmount();
      resolveFull({ streams: [fast], failed: [] });
    } finally {
      streamsSpy.mockRestore();
      readySpy.mockRestore();
      restore();
    }
  });

  test("Bug #10: useSource retry() skips broken picked stream and refetches with bypassCache", async () => {
    const qc = makeQueryClient([[keys.settings, { sourceSort: "best" } as Settings]]);
    const brokenPicked = makeStream("broken-picked", { url: "/downloads/missing-picked.mkv", resolution: 2160 });
    const healthyFallback = makeStream("healthy-fallback", { url: "https://media.example.invalid/healthy.mkv", resolution: 1080 });
    const bypassCalls: boolean[] = [];

    const streamsSpy = spyOn(api, "streams").mockImplementation(async (_ty, _vid, _onPartial, opts) => {
      bypassCalls.push(!!opts?.bypassCache);
      return { streams: [brokenPicked, healthyFallback], failed: [] };
    });
    const restore = stubTauriInvoke(async (cmd, args) => {
      if (cmd === "progress_for" || cmd === "downloads_list") return [];
      if (cmd === "meta") return { id: "tt0086001", type: "movie", name: "Picked Film", videos: [] };
      if (cmd === "resolve_stream" && args.stream?.url === brokenPicked.stream.url) {
        return { kind: "unsupported", reason: "Broken picked file" };
      }
      return null;
    });

    try {
      let src!: ReturnType<typeof useSource>;
      const Probe = () => {
        src = useSource("movie", "tt0086001", "tt0086001", brokenPicked.stream, undefined, NOOP);
        return null;
      };
      const { unmount } = await renderWithQuery(<Probe />, { qc });
      await waitFor(() => src.state.status === "failed");
      expect(src.state.status).toBe("failed");

      await act(async () => src.retry());
      await waitFor(() => src.state.status === "ready");
      expect(bypassCalls).toEqual([true]);
      expect(src.state).toMatchObject({ status: "ready", url: healthyFallback.stream.url });
      await unmount();
    } finally {
      streamsSpy.mockRestore();
      restore();
    }
  });

  test("O13 & Bug #12: memoized useSourceFilters keeps SourceFilterBar stable and StreamResultsBody virtualizes >40 rows with collision-free keys", async () => {
    const qc = makeQueryClient();
    // 60 streams including duplicate URLs and externalUrl-only entries.
    const many: RankedStream[] = [
      makeStream("dup-a", { url: "https://media.example.invalid/same.mkv", addon: "SameAddon" }),
      makeStream("dup-b", { url: "https://media.example.invalid/same.mkv", addon: "SameAddon" }),
      makeStream("ext-1", { externalUrl: "https://ext.example.invalid/1", addon: "ExtAddon" }),
      ...Array.from({ length: 57 }, (_, i) => makeStream(`row-${i}`, { url: `https://media.example.invalid/r-${i}.mkv`, resolution: i % 2 ? 1080 : 720 })),
    ];
    qc.setQueryData(keys.streams("movie", "tt0087001"), { streams: many, failed: [] } as StreamsResult);
    const restore = stubTauriInvoke(async (cmd) => {
      if (cmd === "meta") return { id: "tt0087001", type: "movie", name: "Many Sources Film", videos: [] };
      return null;
    });

    const origErr = console.error;
    const keyErrors: string[] = [];
    console.error = (...args: unknown[]) => {
      const msg = args.map(String).join(" ");
      if (msg.includes("same key")) keyErrors.push(msg);
      origErr(...args);
    };

    try {
      let fRef1: SourceFilters | undefined;
      let fRef2: SourceFilters | undefined;
      let tickBump!: () => void;
      let renders = 0;

      function Probe() {
        const ctrl = useSourcesController({ type: "movie", videoId: "tt0087001", onPick: NOOP });
        if (++renders === 1) fRef1 = ctrl.f;
        else fRef2 = ctrl.f;
        return (
          <div className="ph-src-scroll">
            <SourceFilterBar f={ctrl.f} />
            <StreamResultsBody
              ctrl={ctrl}
              variant="overlay"
              kickerClass="ph-src-kicker"
              footerClass="ph-src-footer"
              statusClass="ph-src-status"
              noteClass="ph-src-note"
              emptyNoMatch={null}
              renderMore={() => null}
            />
          </div>
        );
      }
      function Wrapper() {
        const [, setN] = (require("react") as typeof import("react")).useState(0);
        tickBump = () => setN((n) => n + 1);
        return <Probe />;
      }

      const { container, unmount } = await renderWithQuery(<Wrapper />, { qc });
      await tick(0);
      const before = fRef2 ?? fRef1;
      await act(async () => tickBump());
      expect(fRef2).toBe(before); // Stable SourceFilters identity across unrelated parent re-render!

      // Virtualized (>40 rows): mounts only a small window, NOT all 60 DOM nodes!
      const renderedRows = container.querySelectorAll(".ph-src-row").length;
      expect(renderedRows).toBeGreaterThan(0);
      expect(renderedRows).toBeLessThan(many.length);
      expect(keyErrors).toEqual([]);
      await unmount();
    } finally {
      console.error = origErr;
      restore();
    }
  });
});
