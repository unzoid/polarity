import { afterEach, describe, expect, jest, spyOn, test } from "bun:test";
import { act } from "react";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { useMpvTune } from "../../src/components/player/useMpvTune";
import { MpvMedia } from "../../src/components/player/mpvMedia";
import { PARTIAL_GRACE_MS, TORRENT_OPEN_NO_PEERS_MS, useSource } from "../../src/components/player/useSource";
import { useSourceRecord } from "../../src/components/player/useSourceRecord";
import { useSourcesController } from "../../src/components/shared/sources";
import { api } from "../../src/lib/api";
import { playContext } from "../../src/lib/anime";
import { keys, loadCoordinator, queryClient } from "../../src/lib/net";
import { useReadiness } from "../../src/lib/playback/readiness";
import { resetSourceHistory, sourceRecord } from "../../src/lib/playback/sourceHistory";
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
    filename?: string;
    addon?: string;
    resolution?: number;
    hdr?: boolean;
    otherEpisode?: boolean;
  } = {},
): RankedStream => ({
  stream: {
    ...(opts.infoHash ? { infoHash: opts.infoHash, fileIdx: 0 } : { url: opts.url ?? `https://media.example.invalid/${label}.mkv` }),
    ...(opts.filename ? { behaviorHints: { filename: opts.filename } } : {}),
  },
  addon: opts.addon ?? "Example Addon",
  quality: {
    resolution: opts.resolution ?? 1080,
    hdr: !!opts.hdr,
    dolbyVision: false,
    lowQualitySource: false,
    direct: !opts.infoHash,
    languages: [],
    tags: [],
  },
  label,
  otherEpisode: opts.otherEpisode,
});

afterEach(() => {
  jest.useRealTimers();
  forgetPlayerSourceChoices();
  loadCoordinator.reset();
  localStorage.removeItem("polar.sourceHistory");
  resetSourceHistory(localStorage);
});

describe("C1 / CRITICAL-2 / HIGH-2: torrentOpen/torrentClose stepId, episodeHint & in-flight cancellation", () => {
  test("passes matching stepId & episodeHint and closes immediately if unmounted while torrentOpen is in flight", async () => {
    const prevNotice = getPrefs().torrentNotice;
    setPrefs({ torrentNotice: false });
    playContext.remember("tt0055001", { kitsu: 5501, anilist: 5501 }, [["tt0055001:3:17", 5, 54]]);

    const openCalls: { stepId: number; episodeHint: unknown }[] = [];
    const closeCalls: { stepId: number | null }[] = [];
    let resolveOpen!: (v: { url: string }) => void;

    const openSpy = spyOn(api, "torrentOpen").mockImplementation((_stream, _limits, stepId, episodeHint) => {
      openCalls.push({ stepId, episodeHint });
      return new Promise((r) => (resolveOpen = r));
    });
    const closeSpy = spyOn(api, "torrentClose").mockImplementation(async (_limits, stepId) => {
      closeCalls.push({ stepId: stepId ?? null });
    });

    mockIPC((cmd) => {
      if (cmd === "progress_for" || cmd === "downloads_list") return [];
      return null;
    }, { shouldMockEvents: true });

    const torrentStream = makeStream("pack", { infoHash: "1111111111111111111111111111111111111111" }).stream;

    try {
      const Probe = () => (useSource("series", "tt0055001", "tt0055001:3:17", torrentStream, undefined, NOOP), null);
      const { unmount } = await renderWithQuery(<Probe />);
      await waitFor(() => openCalls.length === 1);
      expect(openCalls).toHaveLength(1);
      expect(openCalls[0]!.episodeHint).toEqual({ season: 3, episode: 17, absolute: [54] });
      const stepId = openCalls[0]!.stepId;

      // Unmount while torrentOpen is still in flight -> cleanup calls torrentClose with exact stepId.
      await unmount();
      expect(closeCalls.at(-1)?.stepId).toBe(stepId);

      // When the in-flight torrentOpen eventually resolves after unmount, it also calls torrentClose with stepId so nothing leaks.
      const countBefore = closeCalls.length;
      resolveOpen({ url: "http://127.0.0.1:9000/ep.mkv" });
      await waitFor(() => closeCalls.length > countBefore);
      expect(closeCalls.length).toBeGreaterThan(countBefore);
      expect(closeCalls.at(-1)?.stepId).toBe(stepId);
    } finally {
      setPrefs({ torrentNotice: prevNotice });
      openSpy.mockRestore();
      closeSpy.mockRestore();
      clearMocks();
    }
  });
});

describe("C4, C6, C7, P1: useSourcesController Kitsu meta, useSource meta wait, blocked torrents, partial grace", () => {
  test("C4: useSourcesController resolves Kitsu videoId to kitsu:<id> for api.meta", async () => {
    const askedMeta: [string, string][] = [];
    const restore = stubTauriInvoke(async (cmd, args) => {
      if (cmd === "meta") {
        askedMeta.push([args.ty, args.id]);
        return { id: args.id, type: args.ty, name: "Titan Vanguard", videos: [] };
      }
      if (cmd === "streams") return { streams: [], failed: [] };
      return null;
    });
    try {
      const Probe = () => (useSourcesController({ type: "series", videoId: "kitsu:12345:6", onPick: NOOP }), null);
      const { unmount } = await renderWithQuery(<Probe />);
      await waitFor(() => askedMeta.length > 0);
      expect(askedMeta).toContainEqual(["series", "kitsu:12345"]);
      expect(askedMeta.some(([, id]) => id === "kitsu")).toBe(false);
      await unmount();
    } finally {
      restore();
    }
  });

  test("C6: useSource waits briefly for in-flight meta so wrongTitle stream at index 0 is skipped", async () => {
    const wrong = makeStream("wrong-4k", { resolution: 2160, filename: "COBALT.S01E01.2160p.WEB-DL.mkv" });
    const right = makeStream("right-1080", { resolution: 1080, filename: "Silver.Harbor.S01E01.1080p.WEB-DL.mkv" });
    const qc = makeQueryClient([
      [keys.streams("series", "tt0066001:1:1"), { streams: [wrong, right], failed: [] } as StreamsResult],
      [keys.settings, { sourceSort: "best" } as Settings],
    ]);
    const restore = stubTauriInvoke(async (cmd) => {
      if (cmd === "progress_for" || cmd === "downloads_list") return [];
      if (cmd === "meta") {
        await new Promise((r) => setTimeout(r, 15));
        return { id: "tt0066001", type: "series", name: "Silver Harbor", details: { originalLanguage: "en" }, videos: [] };
      }
      return null;
    });
    jest.useFakeTimers();
    try {
      let state: ReturnType<typeof useSource>["state"] | undefined;
      const Probe = () => ((state = useSource("series", "tt0066001", "tt0066001:1:1", undefined, undefined, NOOP).state), null);
      const { unmount } = await renderWithQuery(<Probe />, { qc });
      await advanceTimers(20);
      expect(state).toMatchObject({ status: "ready", url: right.stream.url });
      await unmount();
    } finally {
      restore();
    }
  });

  test("P1: useSource starts from partial addon streams after grace window without waiting for hanging addon", async () => {
    const fast = makeStream("fast-1080", { resolution: 1080 });
    queryClient.clear();
    queryClient.setQueryData(keys.settings, { sourceSort: "best" } as Settings);
    let resolveFull!: (v: StreamsResult) => void;
    const streamsSpy = spyOn(api, "streams").mockImplementation((_ty, _vid, onPartial) => {
      setTimeout(() => onPartial?.({ streams: [fast], failed: [], waiting: ["SlowAddon"] }), 10);
      return new Promise<StreamsResult>((r) => (resolveFull = r));
    });
    const restore = stubTauriInvoke(async (cmd) => {
      if (cmd === "progress_for" || cmd === "downloads_list") return [];
      if (cmd === "meta") return { id: "tt0077002", type: "series", name: "Silver Harbor", videos: [] };
      return null;
    });
    jest.useFakeTimers();
    try {
      let state: ReturnType<typeof useSource>["state"] | undefined;
      const Probe = () => ((state = useSource("series", "tt0077002", "tt0077002:1:1", undefined, undefined, NOOP).state), null);
      const { unmount } = await renderWithQuery(<Probe />, { qc: queryClient });
      await advanceTimers(10);
      await advanceTimers(PARTIAL_GRACE_MS + 120);
      expect(state).toMatchObject({ status: "ready", url: fast.stream.url });
      await unmount();
      resolveFull({ streams: [fast], failed: ["SlowAddon"] });
    } finally {
      streamsSpy.mockRestore();
      restore();
      queryClient.clear();
    }
  });

  test("P2: useSource fails over to candidate #2 when torrentOpen gets 0 peers past TORRENT_OPEN_NO_PEERS_MS", async () => {
    const prevNotice = getPrefs().torrentNotice;
    setPrefs({ torrentNotice: false });
    const deadTorrent = makeStream("dead-pack", { infoHash: "2222222222222222222222222222222222222222", resolution: 2160 });
    const goodHttp = makeStream("good-http", { url: "https://media.example.invalid/ep-fallback.mkv", resolution: 720 });
    const qc = makeQueryClient([
      [keys.streams("series", "tt0077009:1:1"), { streams: [deadTorrent, goodHttp], failed: [] } as StreamsResult],
      [keys.settings, { sourceSort: "best" } as Settings],
      [keys.meta("series", "tt0077009"), { id: "tt0077009", type: "series", name: "Silver Harbor", videos: [] }],
      [keys.progress("tt0077009"), []],
    ]);
    const closedSteps: (number | undefined)[] = [];
    const openedSteps: number[] = [];
    const openSpy = spyOn(api, "torrentOpen").mockImplementation((_s, _l, stepId) => {
      openedSteps.push(stepId);
      return new Promise(() => {}); // hangs forever with 0 peers
    });
    const closeSpy = spyOn(api, "torrentClose").mockImplementation(async (_l, stepId) => {
      closedSteps.push(stepId);
    });
    mockIPC((cmd) => {
      if (cmd === "progress_for" || cmd === "downloads_list") return [];
      return null;
    }, { shouldMockEvents: true });

    const origSetTimeout = window.setTimeout;
    const torrentTimeouts: (() => void)[] = [];
    const timerSpy = spyOn(window, "setTimeout").mockImplementation(((fn: TimerHandler, ms?: number, ...args: unknown[]) => {
      if (ms === TORRENT_OPEN_NO_PEERS_MS && typeof fn === "function") {
        torrentTimeouts.push(fn as () => void);
        return 999999 as unknown as number;
      }
      return origSetTimeout.call(window, fn, ms, ...args);
    }) as typeof window.setTimeout);

    let unmountFn: (() => Promise<void>) | undefined;
    try {
      let state: ReturnType<typeof useSource>["state"] | undefined;
      const Probe = () => ((state = useSource("series", "tt0077009", "tt0077009:1:1", undefined, undefined, NOOP).state), null);
      const rendered = await renderWithQuery(<Probe />, { qc });
      unmountFn = rendered.unmount;
      await waitFor(() => torrentTimeouts.length === 1);
      expect(openedSteps).toHaveLength(1);
      expect(torrentTimeouts).toHaveLength(1);
      expect(state?.status).toBe("resolving");

      await act(async () => {
        torrentTimeouts[0]!();
      });
      await waitFor(() => state?.status === "ready");
      expect(closedSteps).toContain(openedSteps[0]);
      expect(state).toMatchObject({ status: "ready", url: goodHttp.stream.url });
    } finally {
      await unmountFn?.();
      timerSpy.mockRestore();
      setPrefs({ torrentNotice: prevNotice });
      openSpy.mockRestore();
      closeSpy.mockRestore();
      clearMocks();
    }
  });
});

describe("M4, M5, M6, P4/PERF-4: filter re-seeding, tag facets, useSourceRecord reset, useMpvTune dedupe, useReadiness", () => {
  test("M4 & M5: useSourceFilters re-seeds on partial updates while untouched and excludes otherEpisode from tagCounts", async () => {
    const sdr = makeStream("sdr", { hdr: false });
    const hdr = makeStream("hdr", { hdr: true });
    const otherHdr = makeStream("other-hdr", { hdr: true, otherEpisode: true });
    const settings = { sourceAutoTags: ["hdr"] } as Settings;

    let f!: SourceFilters;
    function Probe({ list }: { list: RankedStream[] }) {
      f = useSourceFilters(list, settings);
      return null;
    }
    const { rerender, unmount } = await renderWithQuery(<Probe list={[sdr]} />);
    expect(f.filter.tags).toEqual([]);

    // 2nd partial addon delivers HDR stream while untouched -> re-seeds with ["hdr"]!
    await rerender(<Probe list={[sdr, hdr, otherHdr]} />);
    await tick(0);
    expect(f.filter.tags).toEqual(["hdr"]);

    // Clear filter (marks touched) -> M5: hdr facet counts ONLY exact-episode HDR (1), not otherEpisode HDR (2)!
    await act(async () => f.clear());
    expect(f.facets.tags.find((t) => t.key === "hdr")?.count).toBe(1);

    // Further updates while touched do NOT overwrite user's manual clear.
    await rerender(<Probe list={[sdr, hdr, otherHdr, makeStream("hdr2", { hdr: true })]} />);
    await tick(0);
    expect(f.filter.tags).toEqual([]);
    await unmount();
  });

  test("M6: useSourceRecord resets start timer when attemptKey changes during resolving failover", async () => {
    jest.useFakeTimers();
    const cand1 = { addon: "CandOne" };
    const cand2 = { addon: "CandTwo" };
    function Probe({ kind, resolving, started, attempt }: { kind: { addon: string }; resolving: boolean; started: boolean; attempt: number }) {
      useSourceRecord(kind, resolving, started, false, attempt);
      return null;
    }
    const { rerender, unmount } = await renderWithQuery(<Probe kind={cand1} resolving={true} started={false} attempt={0} />);
    await advanceTimers(80, 0);
    // Failover to candidate #2 while resolving stays true -> attempt increments 0 -> 1.
    await rerender(<Probe kind={cand2} resolving={true} started={false} attempt={1} />);
    await advanceTimers(10, 0);
    await rerender(<Probe kind={cand2} resolving={false} started={true} attempt={1} />);
    await flushMicrotasks();
    const rec = sourceRecord("addon", "CandTwo");
    expect(rec).toBeDefined();
    expect(rec!.startMs).toBeLessThan(60);
    await unmount();
  });

  test("PERF-4: useMpvTune deduplicates identical (key, audioChannels) across loadedmetadata and tracks events", async () => {
    const tuneCalls: unknown[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "mpv_tune") tuneCalls.push(args);
    }, { shouldMockEvents: true });

    try {
      const mpv = new MpvMedia();
      await mpv.attach();
      mpv.load("http://127.0.0.1:1/video.mkv");
      await tick(0);

      const Probe = () => (useMpvTune(mpv, false), null);
      const { unmount } = await renderWithQuery(<Probe />);
      expect(tuneCalls).toHaveLength(1);

      // Duplicate loadedmetadata & tracks with same audioChannels (0) fire 0 extra mpv_tune IPCs.
      await emit("mpv://event", { event: "file-loaded" });
      await emit("mpv://property", { name: "track-list", data: [{ id: 1, type: "audio", selected: true, "demux-channel-count": 0 }] });
      await tick(0);
      expect(tuneCalls).toHaveLength(1);

      // Changing channel count to 6 DOES send a new mpv_tune IPC.
      await emit("mpv://property", { name: "track-list", data: [{ id: 1, type: "audio", selected: true, "demux-channel-count": 6 }] });
      await tick(0);
      expect(tuneCalls).toHaveLength(2);
      await unmount();
    } finally {
      clearMocks();
    }
  });

  test("P4: useReadiness uses interactive TIER.degraded so checks still run during critical playback buffering", async () => {
    const readySpy = spyOn(api, "streamReady").mockImplementation(async (): Promise<Readiness> => ({ state: "ready", ms: 42 }));
    const releaseCritical = loadCoordinator.enterCritical();
    try {
      const s = makeStream("interactive-check", { url: "https://media-interactive.example.invalid/ep.mkv" });
      let found: ReadonlyMap<string, Readiness> = new Map();
      const Probe = () => ((found = useReadiness([s], true)), null);
      const { unmount } = await renderWithQuery(<Probe />);
      await waitFor(() => found.get(s.stream.url!)?.state === "ready");
      expect(found.get(s.stream.url!)?.state).toBe("ready");
      await unmount();
    } finally {
      releaseCritical();
      readySpy.mockRestore();
    }
  });
});
