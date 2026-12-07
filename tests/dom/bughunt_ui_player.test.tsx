import { afterEach, beforeEach, describe, expect, mock, spyOn, test } from "bun:test";
import { act, useRef, useState } from "react";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { BookmarksPopover } from "../../src/components/player/BookmarksPopover";
import { CastMedia } from "../../src/components/player/chromecast";
import { MpvMedia, type MediaLike, type MpvTrack } from "../../src/components/player/mpvMedia";
import { OptionsOverlay, type OptionColumn } from "../../src/components/player/OptionsOverlay";
import { Scrubber } from "../../src/components/player/Scrubber";
import { useSkipSegments, type ActiveSkip } from "../../src/components/player/SkipSegments";
import {
  applySubtitleStyleToMpv,
  DEFAULT_SUBTITLE_STYLE,
  Stepper,
  Swatches,
  TEXT_COLORS,
} from "../../src/components/player/SubtitleSettings";
import { useAbLoop, type UseAbLoopResult } from "../../src/components/player/useAbLoop";
import { useChromecast } from "../../src/components/player/useChromecast";
import { usePlayerKeyboard } from "../../src/components/player/usePlayerKeyboard";
import { useProgressSaver } from "../../src/components/player/useProgressSaver";
import { useScrobble, type ScrobbleEvent, type Scrobbler } from "../../src/components/player/useScrobble";
import { useSource } from "../../src/components/player/useSource";
import { useSubtitleSyncKeys } from "../../src/components/player/useSubtitleSyncKeys";
import { useTracks } from "../../src/components/player/useTracks";
import { VideoBackdrop } from "../../src/components/player/VideoBackdrop";
import { YouTubeMedia } from "../../src/components/player/youtubeMedia";
import { DeskPlayerChrome, type DeskPlayerChromeProps } from "../../src/desk/DeskPlayerChrome";
import { DeskPlayerSheets, type DeskPlayerSheetsProps } from "../../src/desk/DeskPlayerSheets";
import { api } from "../../src/lib/api";
import { fileId } from "../../src/lib/localFiles";
import { keys, queryClient } from "../../src/lib/net";
import { setLimiterClockForTests } from "../../src/lib/net/limiter";
import { resetKeepScreenOn } from "../../src/lib/platform/back";
import { appWindow } from "../../src/lib/platform/window";
import {
  bookmarksForVideo,
  EMPTY_AB_LOOP,
  resetBookmarksStore,
} from "../../src/lib/playback/bookmarks";
import { resetTrackMemory } from "../../src/lib/playback/trackMemory";
import { closeSettings, openSettings, resetPrefs, setPrefs } from "../../src/lib/settings";
import { simklReads, simklWrites } from "../../src/lib/simkl/api";
import { setSimklLinkStorage, simklLinkName, type SimklLink } from "../../src/lib/simkl/link";
import { forgetSimklRatings, keepSimklRating } from "../../src/lib/simkl/pull";
import { pendingSimklOps } from "../../src/lib/simkl/queue";
import { traktReads, traktWrites } from "../../src/lib/trakt/api";
import { setTraktLinkStorage, traktLinkName, type TraktLink } from "../../src/lib/trakt/link";
import { forgetTraktRatings, keepTraktRating } from "../../src/lib/trakt/pull";
import { pendingTraktOps } from "../../src/lib/trakt/queue";
import { useDismiss } from "../../src/lib/ui";
import type { RankedStream, SkipSegments, Stream, Video } from "../../src/lib/types";
import { Player } from "../../src/screens/Player";
import { setTvMode } from "../../src/tv/tvMode";
import { fakeMpv, makeQueryClient, renderWithQuery } from "./helpers";
import { byText, click, instantClock, jsonRes, memoryKeychain, press, render, settle, stubFetch, tick, unmountRendered, waitFor } from "./render";

const NOOP = () => {};

class FakeMedia extends EventTarget implements MediaLike {
  currentTime = 0;
  duration: number;
  paused = true;
  ended = false;
  readyState = 4;
  buffered = { length: 1, start: () => 0, end: () => 150 } as unknown as TimeRanges;
  volume = 1;
  muted = false;
  playbackRate = 1;
  seeking = false;
  playCalls = 0;
  pauseCalls = 0;
  constructor(duration = 600) {
    super();
    this.duration = duration;
  }
  async play() {
    this.playCalls++;
    this.paused = false;
    this.ended = false;
  }
  pause() {
    this.pauseCalls++;
    this.paused = true;
  }
  emit(type: string) {
    this.dispatchEvent(new Event(type));
  }
}

function stubAppWindow() {
  return [
    spyOn(appWindow, "onFocusChanged").mockImplementation(() => Promise.resolve(NOOP)),
    spyOn(appWindow, "onResized").mockImplementation(() => Promise.resolve(NOOP)),
    spyOn(appWindow, "isFullscreen").mockImplementation(() => Promise.resolve(false)),
    spyOn(appWindow, "setFullscreen").mockImplementation(() => Promise.resolve()),
    spyOn(appWindow, "canPin").mockImplementation(() => Promise.resolve(false)),
    spyOn(appWindow, "isMinimized").mockImplementation(() => Promise.resolve(false)),
  ];
}

function makeChromeProps(overrides: Partial<DeskPlayerChromeProps> = {}): DeskPlayerChromeProps {
  return {
    type: "movie",
    metaId: "tt1234567",
    title: "Test Film",
    local: false,
    pinned: false,
    fullscreen: false,
    isDesktop: true,
    ready: true,
    started: true,
    paused: false,
    spinner: false,
    chromeVisible: true,
    options: null,
    onExit: NOOP,
    onTogglePlay: NOOP,
    seekStep: 10,
    kicks: { back: 0, forward: 0 },
    onSeekBack: NOOP,
    onSeekForward: NOOP,
    media: new FakeMedia(),
    onSeekTo: NOOP,
    onScrubChange: NOOP,
    timeDisplay: "remaining",
    playRate: 1,
    onCycleClock: NOOP,
    steppingFps: null,
    sleepLeft: null,
    systemVolume: false,
    volume: 1,
    volumeTop: 1,
    muted: false,
    onVolume: NOOP,
    onToggleMute: NOOP,
    brightnessAvailable: false,
    brightnessLevel: null,
    onBrightness: NOOP,
    airplay: { available: false, casting: false, pick: NOOP },
    chromecast: { available: false, casting: null, devices: [], start: NOOP, stop: NOOP },
    canMini: false,
    mini: false,
    onToggleMini: NOOP,
    canPin: false,
    onTogglePin: NOOP,
    showFill: false,
    crop: "fit",
    onCycleCrop: NOOP,
    touchLockAvailable: false,
    onTouchLock: NOOP,
    onToggleFullscreen: NOOP,
    canShoot: false,
    shotSaved: false,
    onScreenshot: NOOP,
    onRevealScreenshot: NOOP,
    canHandOff: false,
    otherPlayers: [],
    onHandOff: NOOP,
    watchLog: false,
    onCopyWatchLog: NOOP,
    onMoreOpenChange: NOOP,
    rate: 1,
    inParty: false,
    canParty: false,
    castingAway: false,
    partyMembers: 0,
    onPlayNext: NOOP,
    onOpenSheet: NOOP,
    controlHover: { onPointerEnter: NOOP, onPointerLeave: NOOP },
    ...overrides,
  };
}

function makeSheetsProps(overrides: Partial<DeskPlayerSheetsProps> = {}): DeskPlayerSheetsProps {
  return {
    media: new FakeMedia(),
    options: null,
    instant: true,
    onClose: NOOP,
    speeds: [0.5, 1, 1.5, 2],
    rate: 1,
    onRate: NOOP,
    speedLabel: (r) => `${r}x`,
    type: "series",
    sleepChoice: "off",
    onSleepChoice: NOOP,
    audioOptions: [],
    onSelectAudio: NOOP,
    canAudioSettings: false,
    audioSettingsOpen: false,
    onToggleAudioSettings: NOOP,
    audioDelay: 0,
    onAudioDelay: NOOP,
    subOptions: [],
    onSelectSub: NOOP,
    subsLoading: false,
    subSettingsOpen: false,
    onToggleSubSettings: NOOP,
    subStyle: DEFAULT_SUBTITLE_STYLE,
    onSubStyleChange: NOOP,
    subDelay: 0,
    onSubDelay: NOOP,
    secondSubtitles: false,
    canPosition: true,
    local: false,
    seasonGroups: [{ id: 1, label: "Season 1", detail: "100 episodes" }],
    shownSeason: 1,
    onSeason: NOOP,
    episodes: [],
    playing: "ep-1",
    progress: new Map(),
    still: () => undefined,
    onPlayEpisode: NOOP,
    folderItems: [],
    shuffling: false,
    onToggleShuffle: NOOP,
    sourceFilters: {
      resolutions: [],
      qualities: [],
      audio: [],
      hdr: false,
      cached: false,
      activeCount: 0,
      toggle: NOOP,
      reset: NOOP,
    } as unknown as DeskPlayerSheetsProps["sourceFilters"],
    hiddenSources: 0,
    sourceOptions: [],
    onSelectSource: NOOP,
    canParty: true,
    partyPanel: null,
    ...overrides,
  };
}

beforeEach(() => {
  localStorage.clear();
  resetPrefs();
  resetBookmarksStore();
  resetTrackMemory(undefined);
  closeSettings();
  setTvMode(false);
});

afterEach(async () => {
  await unmountRendered();
  resetKeepScreenOn();
  clearMocks();
  closeSettings();
  setTvMode(false);
  resetPrefs();
  localStorage.clear();
});

// ---------------------------------------------------------------------------
// UI-8: Player Troubleshoot fixes preserve local files/picked streams and gate htmlFallback
// ---------------------------------------------------------------------------
describe("UI-8: Player runPlaybackFix and useSource retry", () => {
  test("prefs fix reloads ready picked/local stream in-place without querying add-ons", async () => {
    const winSpies = stubAppWindow();
    const mpvLoads: Array<{ url: string; owner: number }> = [];
    let streamsAsked = 0;

    mockIPC(
      (cmd, payload) => {
        if (cmd === "mpv_available") return true;
        if (cmd === "mpv_load") {
          const p = payload as { url: string; owner: number };
          mpvLoads.push({ url: p.url, owner: p.owner });
          return null;
        }
        if (cmd === "mpv_stop" || cmd === "mpv_set" || cmd === "mpv_tune" || cmd === "mpv_command") return null;
        if (cmd === "streams") {
          streamsAsked++;
          return { streams: [], failed: [], asked: [] };
        }
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players" || cmd === "recent_files") return [];
        if (cmd === "meta") return { id: "tt0008001", type: "movie", name: "Picked Movie", videos: [] };
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, true],
      [keys.meta("movie", "tt0008001"), { id: "tt0008001", type: "movie", name: "Picked Movie", videos: [] }],
      [keys.progress("tt0008001"), []],
    ]);

    try {
      const pickedUrl = "https://media.example.invalid/picked-hwdec.mkv";
      const { container } = await renderWithQuery(
        <Player
          type="movie"
          metaId="tt0008001"
          videoId="tt0008001"
          stream={{ url: pickedUrl }}
        />,
        { qc, router: true, account: "signed-out" },
      );

      await waitFor(() => mpvLoads.length >= 1, 800);
      expect(mpvLoads[0].url).toBe(pickedUrl);

      // Simulate an hwdec decode error from mpv while source.state.status === "ready".
      await act(async () => {
        await emit("mpv://event", {
          event: "end-file",
          reason: "error",
          file_error: "hwdec vaapi init failed",
          owner: mpvLoads[0].owner,
        });
      });

      const findFixBtn = () =>
        [...container.querySelectorAll("button")].find((b) => b.textContent?.includes("Switch to software decoding"));
      await waitFor(findFixBtn, 800);
      const fixBtn = findFixBtn();
      expect(fixBtn).toBeDefined();

      await click(fixBtn!);
      await waitFor(() => mpvLoads.length >= 2, 800);

      // Same picked URL reloaded in-place via reloadSeq; zero add-on queries!
      expect(mpvLoads[1].url).toBe(pickedUrl);
      expect(streamsAsked).toBe(0);
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });

  test("local file retry in useSource does not discard picked file or query add-ons, and failed source hides htmlFallback", async () => {
    const winSpies = stubAppWindow();
    let streamsAsked = 0;
    const localPath = "/videos/demo.mkv";
    const fid = fileId(localPath);

    mockIPC(
      (cmd) => {
        if (cmd === "mpv_available") return true;
        if (cmd === "resolve_stream") return { kind: "url", url: localPath };
        if (cmd === "streams") {
          streamsAsked++;
          return { streams: [], failed: [], asked: ["AddonA"] };
        }
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players") return [];
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, true],
      [keys.downloads, []],
      [keys.progress(fid), []],
      [keys.settings, { maxResolution: "4k", preferHdr: true, preferDolbyVision: false, preferOriginalAudio: false }],
    ]);

    // 1. useSource retry on local file keeps the file instead of querying add-ons
    let latest!: ReturnType<typeof useSource>;
    const localStream: Stream = { url: localPath, name: "demo" };
    function Probe() {
      latest = useSource("movie", fid, fid, localStream, undefined, NOOP);
      return null;
    }

    try {
      await renderWithQuery(<Probe />, { qc });
      await waitFor(() => latest.state.status === "ready", 500);
      expect(latest.state.status === "ready" && latest.state.url).toBe(localPath);

      await act(async () => latest.retry());
      await waitFor(() => latest.state.status === "ready", 500);
      expect(latest.state.status === "ready" && latest.state.url).toBe(localPath);
      expect(streamsAsked).toBe(0);

      // 2. When source.state.status === "failed", PlayerStatusHost must NOT offer htmlFallback
      const qcFailed = makeQueryClient([
        [keys.mpv, true],
        [keys.meta("movie", "tt0008002"), { id: "tt0008002", type: "movie", name: "No Source Film", videos: [] }],
        [keys.progress("tt0008002"), []],
        [keys.downloads, []],
        [keys.streams("movie", "tt0008002"), { streams: [], failed: [], asked: ["AddonA"] }],
      ]);
      const { container } = await renderWithQuery(
        <Player type="movie" metaId="tt0008002" videoId="tt0008002" />,
        { qc: qcFailed, router: true, account: "signed-out" },
      );
      await waitFor(() => container.textContent?.includes("No sources") || container.querySelector(".player-status"), 800);
      await tick(20);
      const htmlFallbackBtn = [...container.querySelectorAll("button")].find((b) =>
        b.textContent?.toLowerCase().includes("built-in player"),
      );
      expect(htmlFallbackBtn).toBeUndefined();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });
});

// ---------------------------------------------------------------------------
// UI-9: Swatches custom color picker captures value before 120ms debounce in React 19
// ---------------------------------------------------------------------------
describe("UI-9: Swatches custom color picker", () => {
  test("preserves picked custom color across React 19 controlled restore and commits uppercase after debounce", async () => {
    const picked: string[] = [];

    function Harness() {
      const [color, setColor] = useState("#FFFFFF");
      return (
        <Swatches
          value={color}
          options={TEXT_COLORS}
          onChange={(c) => {
            picked.push(c);
            setColor(c);
          }}
        />
      );
    }

    const { container } = await render(<Harness />);
    const input = container.querySelector<HTMLInputElement>('input[type="color"]')!;
    expect(input.value).toBe("#ff7a59");

    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      setter?.call(input, "#00ff00");
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new Event("change", { bubbles: true }));
    });

    // Must not snap back to "#ff7a59" before the debounce completes
    expect(input.value).toBe("#00ff00");

    await act(async () => {
      await new Promise((r) => setTimeout(r, 150));
    });
    expect(picked).toEqual(["#00FF00"]);
    expect(input.value).toBe("#00ff00");

    // Clicking a preset cancels an in-flight custom debounce
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      setter?.call(input, "#112233");
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await click(container.querySelector('button[aria-label="Yellow"]'));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 150));
    });
    expect(picked).toEqual(["#00FF00", "#FFE45C"]);
  });
});

// ---------------------------------------------------------------------------
// UI-10: useAbLoop immediately seeks to pointA on activation at >= pointB & scales delta by playbackRate
// ---------------------------------------------------------------------------
describe("UI-10: useAbLoop HTML5/Cast looping", () => {
  test("seeks to pointA immediately when marking B at currentTime >= B, loops at 3x speed, and respects seeking", async () => {
    const media = new FakeMedia(300);
    media.paused = false;
    let latest!: UseAbLoopResult;

    function Harness() {
      latest = useAbLoop(media, "ep-ab");
      return null;
    }

    await render(<Harness />);

    // Set A at 10s, advance to 20s, mark B via cycle() -> immediately seeks to 10s
    media.currentTime = 10;
    await act(async () => void latest.cycle());
    media.currentTime = 20;
    await act(async () => void latest.cycle());
    expect(latest.active).toBe(true);
    expect(media.currentTime).toBe(10);

    // At 3x speed with 1s Cast-like tick crossing B (18 -> 21, delta=3.0s) -> loops back to 10s
    media.playbackRate = 3;
    media.currentTime = 18;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(18);

    media.currentTime = 21;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(10);

    // Explicit seeking event across B does not loop back
    media.currentTime = 19;
    await act(async () => media.emit("timeupdate"));
    media.seeking = true;
    media.currentTime = 20.5;
    await act(async () => {
      media.emit("seeking");
      media.emit("timeupdate");
    });
    expect(media.currentTime).toBe(20.5);
    media.seeking = false;
    await act(async () => media.emit("seeked"));
    media.currentTime = 21.5;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(21.5);
  });
});

// ---------------------------------------------------------------------------
// UI-11: useChromecast device switching preserves position, doesn't kill Device B, stops orphan on unmount
// ---------------------------------------------------------------------------
describe("UI-11: useChromecast switching and unmount safety", () => {
  test("switching Device A -> B seeds start time from Device A, does not call cast_stop on switch, and stops on unmount mid-connect", async () => {
    const playCalls: Array<{ device: string; start: number }> = [];
    let stopCalls = 0;
    let nextId = 1;
    let resolvePendingPlay: ((id: number) => void) | null = null;
    let deferPlay = false;

    mockIPC(
      (cmd, payload) => {
        if (cmd === "cast_devices") {
          return [
            { id: "dev-a", name: "Living Room TV", model: "Chromecast" },
            { id: "dev-b", name: "Bedroom TV", model: "Chromecast" },
          ];
        }
        if (cmd === "cast_play") {
          const p = payload as { device: string; start: number };
          playCalls.push({ device: p.device, start: p.start });
          if (deferPlay) {
            return new Promise<number>((resolve) => {
              resolvePendingPlay = resolve;
            });
          }
          return nextId++;
        }
        if (cmd === "cast_stop") {
          stopCalls++;
          return null;
        }
        return null;
      },
      { shouldMockEvents: true },
    );

    const base = new FakeMedia(1200);
    base.currentTime = 15;
    base.paused = false;

    let latest!: ReturnType<typeof useChromecast>;
    function Harness() {
      latest = useChromecast({
        media: base,
        url: "https://media.example.invalid/movie.mp4",
        title: "Test Movie",
        enabled: true,
        onProblem: NOOP,
      });
      return null;
    }

    const devA = { id: "dev-a", name: "Living Room TV", model: "Chromecast" };
    const devB = { id: "dev-b", name: "Bedroom TV", model: "Chromecast" };

    const view = await render(<Harness />);

    // Start casting on Device A
    await act(async () => {
      latest.start(devA);
      await tick(20);
    });
    expect(latest.casting?.id).toBe("dev-a");
    expect(playCalls[0]).toEqual({ device: "dev-a", start: 15 });

    // Advance Device A's CastMedia position to 240s while base stays paused at 15s
    await act(async () => {
      await emit("cast://status", {
        kind: "status",
        cast: 1,
        state: "paused",
        position: 240,
        duration: 1200,
        volume: 0.8,
        muted: false,
      });
      await tick(10);
    });
    expect(latest.media?.currentTime).toBe(240);
    expect(base.currentTime).toBe(15);

    // Switch directly to Device B
    await act(async () => {
      latest.start(devB);
      await tick(20);
    });
    expect(latest.casting?.id).toBe("dev-b");
    expect(playCalls[1]).toEqual({ device: "dev-b", start: 240 });
    // Crucial: switching sessions must NOT call cast_stop and kill Device B!
    expect(stopCalls).toBe(0);

    // Unmounting while casting calls cast_stop once
    await view.unmount();
    expect(stopCalls).toBe(1);

    // Now test unmounting mid-cast_play stops the orphaned cast
    deferPlay = true;
    stopCalls = 0;
    const view2 = await render(<Harness />);
    await act(async () => {
      latest.start(devA);
      await tick(10);
    });
    await view2.unmount();
    expect(stopCalls).toBeGreaterThanOrEqual(1);
    const beforeResolve = stopCalls;
    await act(async () => {
      resolvePendingPlay?.(99);
      await tick(10);
    });
    expect(stopCalls).toBeGreaterThan(beforeResolve);
  });
});

// ---------------------------------------------------------------------------
// UI-12 & UI-24: useTracks races, error/Blob guards, media-switch reset, secondary sub deadlock
// ---------------------------------------------------------------------------
describe("UI-12 & UI-24: useTracks async guards, media switch reset, and secondary subtitle auto-pick", () => {
  test("UI-12: guards selectSubtitle races, catches subtitleVtt errors, leaks zero Blobs on unmount, and resets state across media switch", async () => {
    const subs = [
      { id: "s1", url: "https://subs.example.invalid/slow.srt", lang: "eng", addon: "SubA" },
      { id: "s2", url: "https://subs.example.invalid/fail.srt", lang: "fre", addon: "SubB" },
    ];
    let resolveSlow!: (v: string) => void;
    const createdBlobs: string[] = [];
    const revokedBlobs: string[] = [];

    const createSpy = spyOn(URL, "createObjectURL").mockImplementation(() => {
      const url = `blob:test-${createdBlobs.length + 1}`;
      createdBlobs.push(url);
      return url;
    });
    const revokeSpy = spyOn(URL, "revokeObjectURL").mockImplementation((u: string) => {
      revokedBlobs.push(u);
    });
    const subVttSpy = spyOn(api, "subtitleVtt").mockImplementation((url: string) => {
      if (url.includes("fail.srt")) return Promise.reject(new Error("404 subtitle"));
      return new Promise<string>((r) => {
        resolveSlow = r;
      });
    });

    mockIPC((cmd) => (cmd === "subtitles" ? subs : null));

    const video = document.createElement("video");
    const prefChanges: Array<{ audioLanguage?: string; subtitleLanguage?: string }> = [];
    let latest!: ReturnType<typeof useTracks>;

    function Probe({ media }: { media: MediaLike | null }) {
      latest = useTracks(media, "movie", "tt0012001", { audio: "", subtitle: "" }, (p) => prefChanges.push(p), {}, true);
      return null;
    }

    try {
      const { rerender, unmount } = await renderWithQuery(<Probe media={video} />);
      await waitFor(() => latest.subtitles.length === 3, 400);
      const slowId = latest.subtitles.find((s) => s.label === "English")!.id;
      const failId = latest.subtitles.find((s) => s.label === "French")!.id;

      // 1. Start slow subtitle, then immediately switch to Off -> slow completion must be ignored & create 0 Blobs
      let slowPromise!: Promise<void>;
      await act(async () => {
        slowPromise = latest.selectSubtitle(slowId, true);
        await latest.selectSubtitle("off", true);
      });
      expect(latest.subId).toBe("off");
      await act(async () => {
        resolveSlow("WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHello");
        await slowPromise;
      });
      expect(latest.subId).toBe("off");
      expect(createdBlobs.length).toBe(0);
      expect(prefChanges.at(-1)).toEqual({ subtitleLanguage: "" });

      // 2. Failing subtitleVtt is caught cleanly and reverts subId back to "off"
      await act(async () => {
        await latest.selectSubtitle(failId, true);
      });
      expect(latest.subId).toBe("off");

      // 3. Switch from mpv (with tracks) to CastMedia -> resets stale mpv tracks immediately
      const m = fakeMpv([
        { id: 1, type: "audio", lang: "eng" },
        { id: 1, type: "sub", lang: "eng" },
      ]);
      await rerender(<Probe media={m.mpv} />);
      await act(async () => void m.mpv.dispatchEvent(new Event("loadedmetadata")));
      expect(latest.audio.length).toBe(1);
      expect(latest.subtitles.some((s) => s.id === "emb:1")).toBe(true);

      await rerender(<Probe media={new CastMedia(0)} />);
      expect(latest.audio).toEqual([]);
      expect(latest.subtitles.some((s) => s.id === "emb:1")).toBe(false);

      // 4. Unmounting mid-flight subtitleVtt leaks zero Blobs
      await rerender(<Probe media={video} />);
      let inflight!: Promise<void>;
      await act(async () => {
        inflight = latest.selectSubtitle(slowId, true);
      });
      await unmount();
      await act(async () => {
        resolveSlow("WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nLate");
        await inflight;
      });
      expect(createdBlobs.length - revokedBlobs.length).toBe(0);

      // 5. mpv selectSecond superseded while awaiting addedTrack does not apply stale secondary-sid or pref
      const m2 = fakeMpv([{ id: 1, type: "audio", lang: "eng" }, { id: 1, type: "sub", lang: "eng" }]);
      let latest2!: ReturnType<typeof useTracks>;
      function Probe2() {
        latest2 = useTracks(m2.mpv, "movie", "tt0012002", { audio: "", subtitle: "" }, NOOP, {}, true);
        return null;
      }
      const view2 = await renderWithQuery(<Probe2 />);
      await waitFor(() => latest2.subtitles.length === 3, 400);
      const secSlow = latest2.subtitles.find((s) => s.label === "English")!.id;
      let secPending!: Promise<void>;
      await act(async () => {
        secPending = latest2.selectSecond(secSlow, true);
        await latest2.selectSecond("off", true);
      });
      // Late track arrives for superseded sub-add -> must NOT override secondary-sid ("no")
      await act(async () => {
        m2.mpv.tracks = [
          ...m2.mpv.tracks,
          { id: 9, type: "sub", lang: "eng", external: true, "external-filename": "https://subs.example.invalid/slow.srt" },
        ];
        m2.mpv.dispatchEvent(new Event("tracks"));
        await secPending;
      });
      expect(m2.set.get("secondary-sid")).toBe("no");
      expect(latest2.secondId).toBe("off");
      await view2.unmount();
    } finally {
      createSpy.mockRestore();
      revokeSpy.mockRestore();
      subVttSpy.mockRestore();
    }
  });

  test("UI-24: auto-selects second subtitle even when primary subtitle language is Off or user chose early", async () => {
    setPrefs({ secondSubtitles: true, secondSubtitleLanguage: "ja" });
    const tracks: MpvTrack[] = [
      { id: 1, type: "audio", lang: "eng" },
      { id: 1, type: "sub", lang: "eng" },
      { id: 2, type: "sub", lang: "jpn" },
    ];

    // Case 1: primary subtitle preference is "" ("Off")
    const a = fakeMpv(tracks);
    function ProbeA() {
      useTracks(a.mpv, "movie", "tt0024001", { audio: "", subtitle: "" }, NOOP, {}, false);
      return null;
    }
    const viewA = await renderWithQuery(<ProbeA />);
    await act(async () => void a.mpv.dispatchEvent(new Event("loadedmetadata")));
    expect(a.set.get("secondary-sid")).toBe(2);
    await viewA.unmount();

    // Case 2: user manually selects primary subtitle BEFORE loadedmetadata fires
    const b = fakeMpv(tracks);
    let latestB!: ReturnType<typeof useTracks>;
    function ProbeB() {
      latestB = useTracks(b.mpv, "movie", "tt0024002", { audio: "", subtitle: "en" }, NOOP, {}, false);
      return null;
    }
    const viewB = await renderWithQuery(<ProbeB />);
    await act(async () => {
      await latestB.selectSubtitle("emb:1", true);
    });
    await act(async () => void b.mpv.dispatchEvent(new Event("loadedmetadata")));
    expect(b.set.get("secondary-sid")).toBe(2);
    await viewB.unmount();
  });
});

// ---------------------------------------------------------------------------
// UI-13: VideoBackdrop skips non-HTMLVideoElement adapters (CastMedia / YouTubeMedia)
// ---------------------------------------------------------------------------
describe("UI-13: VideoBackdrop non-HTMLVideoElement guard", () => {
  test("does not invoke drawImage or spin rAF loops on CastMedia or YouTubeMedia", async () => {
    let drawCalls = 0;
    const origGetContext = HTMLCanvasElement.prototype.getContext;
    const ctxStub = {
      filter: "",
      drawImage: () => {
        drawCalls++;
        throw new TypeError("Failed to execute drawImage");
      },
      clearRect: NOOP,
    };
    (HTMLCanvasElement.prototype as unknown as { getContext: () => unknown }).getContext = () => ctxStub;
    const rafSpy = spyOn(globalThis, "requestAnimationFrame");

    try {
      const cast = new CastMedia(10);
      cast.update({ kind: "status", cast: 1, state: "playing", position: 10, duration: 600, volume: 1, muted: false });
      const yt = new YouTubeMedia(NOOP);

      rafSpy.mockClear();
      const v1 = await render(<VideoBackdrop media={cast} />);
      await tick(25);
      expect(drawCalls).toBe(0);
      expect(rafSpy).not.toHaveBeenCalled();
      await v1.unmount();

      rafSpy.mockClear();
      const v2 = await render(<VideoBackdrop media={yt} />);
      await tick(25);
      expect(drawCalls).toBe(0);
      expect(rafSpy).not.toHaveBeenCalled();
      await v2.unmount();
    } finally {
      HTMLCanvasElement.prototype.getContext = origGetContext;
      rafSpy.mockRestore();
    }
  });
});

// ---------------------------------------------------------------------------
// UI-14: useScrobble waits for finite duration on MpvMedia before sending start/stop/missed
// ---------------------------------------------------------------------------
describe("UI-14: useScrobble deferred duration arrival", () => {
  test("sends start when duration arrives after playing=true, then stop and missed on unmount", async () => {
    const events: Array<{ event: ScrobbleEvent; progress: number }> = [];
    const missed: string[] = [];
    const scrobbler: Scrobbler<{ id: string }> = {
      refOf: (id) => ({ id }),
      send: async (_ref, event, progress) => {
        events.push({ event, progress });
        return "none";
      },
      missed: (id) => missed.push(id),
    };

    const media = new FakeMedia(Number.NaN);
    media.currentTime = 10;
    media.paused = false;

    function Harness({ playing }: { playing: boolean }) {
      const ref = useRef<MediaLike | null>(media);
      useScrobble(scrobbler, { media: ref, videoId: "tt0014001:1:1", type: "series", playing, enabled: true });
      return null;
    }

    const view = await render(<Harness playing />);
    await settle();
    expect(events).toEqual([]);

    // Duration arrives later via durationchange
    media.duration = 1000;
    media.currentTime = 20;
    await act(async () => media.emit("durationchange"));
    await settle();
    expect(events).toEqual([{ event: "start", progress: 2 }]);

    // Unmount at watched progress (95%) -> stop + missed both fire!
    media.currentTime = 950;
    await view.unmount();
    await settle();
    expect(events).toEqual([
      { event: "start", progress: 2 },
      { event: "stop", progress: 95 },
    ]);
    expect(missed).toEqual(["tt0014001:1:1"]);
  });
});

// ---------------------------------------------------------------------------
// UI-17 & UI-44: DeskPlayerSheets virtualized episodes drawer & TV ownsArrows
// ---------------------------------------------------------------------------
describe("UI-17 & UI-44: DeskPlayerSheets episodes calibration and TV text input arrows", () => {
  test("UI-17: calibrates real row height, clamps nextStart below count, and recenters on playing change", async () => {
    const episodes: Video[] = Array.from({ length: 100 }, (_, i) => ({
      id: `ep-${i + 1}`,
      title: `Episode ${i + 1}`,
      season: 1,
      episode: i + 1,
    }));

    const roCallbacks: Array<() => void> = [];
    const OrigRO = globalThis.ResizeObserver;
    class MockRO {
      constructor(cb: ResizeObserverCallback) {
        roCallbacks.push(() => cb([], this as unknown as ResizeObserver));
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    }
    (globalThis as unknown as { ResizeObserver: unknown }).ResizeObserver = MockRO;

    // Mock real row height = 81px (much smaller than 156px estimate) on <li> episode items
    const origOffsetHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");
    Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
      configurable: true,
      get() {
        return (this as HTMLElement).classList?.contains("dk-pl-ep-item") ? 81 : 0;
      },
    });

    try {
      const view = await renderWithQuery(
        <DeskPlayerSheets {...makeSheetsProps({ options: "episodes", episodes, playing: "ep-80" })} />,
      );

      // Playing episode 80 is mounted and marked aria-current="true"
      const currentRow = view.container.querySelector('.dk-pl-ep-item[aria-current="true"]');
      expect(currentRow).not.toBeNull();
      expect(currentRow?.textContent).toContain("80.");

      // Simulate huge overshot scrollTop + ResizeObserver tick -> must NEVER render 0 rows
      const scroller = view.container.querySelector<HTMLDivElement>(".dk-pl-ep-scroll")!;
      scroller.scrollTop = 25000;
      await act(async () => {
        roCallbacks.forEach((fn) => fn());
        await tick(30);
      });
      expect(view.container.querySelectorAll(".dk-pl-ep-item").length).toBeGreaterThan(0);

      // Switching `playing` within the same season recenters the window onto Ep 20
      await view.rerender(
        <DeskPlayerSheets {...makeSheetsProps({ options: "episodes", episodes, playing: "ep-20" })} />,
      );
      const current20 = view.container.querySelector('.dk-pl-ep-item[aria-current="true"]');
      expect(current20).not.toBeNull();
      expect(current20?.textContent).toContain("20.");
    } finally {
      (globalThis as unknown as { ResizeObserver: unknown }).ResizeObserver = OrigRO;
      if (origOffsetHeight) Object.defineProperty(HTMLElement.prototype, "offsetHeight", origOffsetHeight);
      else delete (HTMLElement.prototype as unknown as Record<string, unknown>).offsetHeight;
    }
  });

  test("UI-44: TV DeskSheet capture keydown respects ownsArrows for text inputs", async () => {
    setTvMode(true);
    const { container } = await renderWithQuery(
      <DeskPlayerSheets
        {...makeSheetsProps({
          options: "party",
          canParty: true,
          partyPanel: (
            <div>
              <input type="text" className="test-party-input" defaultValue="hello" />
              <button type="button">Send</button>
            </div>
          ),
        })}
      />,
    );

    const input = container.querySelector<HTMLInputElement>(".test-party-input")!;
    input.focus();
    input.setSelectionRange(2, 2);

    // ArrowLeft inside the middle of text belongs to the input, NOT DeskSheet spatial nav
    const leftEvent = new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true, cancelable: true });
    await act(async () => void input.dispatchEvent(leftEvent));
    expect(leftEvent.defaultPrevented).toBe(false);

    // ArrowDown escapes single-line input to spatial nav
    const downEvent = new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true });
    await act(async () => void input.dispatchEvent(downEvent));
    expect(downEvent.defaultPrevented).toBe(true);
  });
});

// ---------------------------------------------------------------------------
// UI-19: DeskRatingPills clears Simkl and Trakt on active bucket click (including granular ratings)
// ---------------------------------------------------------------------------
describe("UI-19: DeskRatingPills unrating Simkl + Trakt granular ratings", () => {
  test("clicking active pill matching granular 7/10 clears both Trakt and Simkl (sends null)", async () => {
    const restoreLimiters = [simklReads, simklWrites, traktReads, traktWrites].map((l) =>
      setLimiterClockForTests(l, instantClock()),
    );
    const traktLink: TraktLink = {
      token: "TOKEN",
      refreshToken: "REFRESH",
      expiresAt: Date.now() + 6 * 86_400_000,
      slug: "tester",
      name: "Tester",
    };
    const simklLink: SimklLink = {
      token: "TOKEN",
      refreshToken: "REFRESH",
      expiresAt: Date.now() + 6 * 86_400_000,
      account: 99,
      name: "Tester",
    };
    setTraktLinkStorage(memoryKeychain([[traktLinkName(null), JSON.stringify(traktLink)]]).storage);
    setSimklLinkStorage(memoryKeychain([[simklLinkName(null), JSON.stringify(simklLink)]]).storage);
    forgetTraktRatings(null);
    forgetSimklRatings(null);
    keepTraktRating(null, "tt1234567", 7);
    keepSimklRating(null, "tt1234567", 7);

    const calls: Array<{ url: string; body: unknown }> = [];
    const restoreFetch = stubFetch(async (url, init) => {
      calls.push({ url, body: init.body ? JSON.parse(String(init.body)) : null });
      return jsonRes({}, 200);
    });

    try {
      const { container } = await renderWithQuery(<DeskPlayerChrome {...makeChromeProps({ metaId: "tt1234567" })} />);
      const likeBtn = container.querySelector<HTMLButtonElement>('button[aria-label="I like this"]')!;
      expect(likeBtn.getAttribute("aria-pressed")).toBe("true");

      // Clicking the active "I like this" pill (which matches 7/10) must CLEAR both Trakt and Simkl instead of setting 8
      await click(likeBtn);
      await waitFor(() => calls.some((c) => c.url.includes("api.simkl.com/sync/ratings/remove")), 400);
      await waitFor(() => calls.some((c) => c.url.includes("api.trakt.tv/sync/ratings/remove")), 400);
      expect(calls.some((c) => c.url.includes("/sync/ratings/remove") && c.url.includes("simkl"))).toBe(true);
      expect(calls.some((c) => c.url.includes("/sync/ratings/remove") && c.url.includes("trakt"))).toBe(true);
      expect(likeBtn.getAttribute("aria-pressed")).toBe("false");
      expect(pendingSimklOps(null)).toEqual([]);
      expect(pendingTraktOps(null)).toEqual([]);
    } finally {
      restoreFetch();
      restoreLimiters.forEach((r) => r());
      setTraktLinkStorage(undefined);
      setSimklLinkStorage(undefined);
      forgetTraktRatings(null);
      forgetSimklRatings(null);
    }
  });
});

// ---------------------------------------------------------------------------
// UI-21: Sleep timer ended modal wakes on play/toggle and exempts Space/Enter
// ---------------------------------------------------------------------------
describe("UI-21: sleep-ended keyboard exemption and wake on resume", () => {
  test("usePlayerKeyboard lets Space/Enter click buttons inside .sleep-ended instead of hijacking playPause", async () => {
    const actions: string[] = [];
    function Harness() {
      usePlayerKeyboard(true, (a) => {
        actions.push(a);
        return true;
      }, NOOP);
      return (
        <div className="sleep-ended" role="dialog">
          <button type="button" className="resume-btn">Resume</button>
        </div>
      );
    }

    const { container } = await render(<Harness />);
    const btn = container.querySelector<HTMLButtonElement>(".resume-btn")!;
    btn.focus();

    const spaceEvt = new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
    await act(async () => void btn.dispatchEvent(spaceEvt));
    expect(spaceEvt.defaultPrevented).toBe(false);
    expect(actions).toEqual([]);

    const enterEvt = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
    await act(async () => void btn.dispatchEvent(enterEvt));
    expect(enterEvt.defaultPrevented).toBe(false);
    expect(actions).toEqual([]);
  });

  test("Player togglePlay wakes sleep timer when asleep instead of resuming silent playback behind stuck dialog", async () => {
    const winSpies = stubAppWindow();
    const origSetTimeout = window.setTimeout;
    const sleepTimerCallbacks: Array<() => void> = [];
    mockIPC(
      (cmd) => {
        if (cmd === "mpv_available") return false;
        if (cmd === "stream_probe") return "https://media.example.invalid/sleep.mp4";
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players") return [];
        if (cmd === "meta") return { id: "tt0021001", type: "movie", name: "Sleep Test", videos: [] };
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, false],
      [keys.meta("movie", "tt0021001"), { id: "tt0021001", type: "movie", name: "Sleep Test", videos: [] }],
      [keys.progress("tt0021001"), []],
    ]);

    try {
      const { container } = await renderWithQuery(
        <Player
          type="movie"
          metaId="tt0021001"
          videoId="tt0021001"
          stream={{ url: "https://media.example.invalid/sleep.mp4" }}
        />,
        { qc, router: true, account: "signed-out" },
      );

      await waitFor(() => container.querySelector("video.player-video"), 800);
      const video = container.querySelector<HTMLVideoElement>("video.player-video")!;
      Object.defineProperty(video, "duration", { value: 600, configurable: true });
      Object.defineProperty(video, "currentTime", { value: 599, writable: true, configurable: true });
      let playCount = 0;
      video.play = () => {
        playCount++;
        return Promise.resolve();
      };

      await act(async () => {
        video.dispatchEvent(new Event("loadedmetadata"));
        video.dispatchEvent(new Event("playing"));
      });

      // Open Sleep Timer sheet and select "When this video ends"
      await click(container.querySelector('button[aria-label="Sleep Timer"]'));
      await waitFor(() => byText(container, "button", "When this video ends"), 400);
      await click(byText(container, "button", "When this video ends")!);

      // Emit ended so sleep timer falls asleep (sleepGain=0, .sleep-ended mounted)
      await act(async () => {
        video.dispatchEvent(new Event("ended"));
      });
      await waitFor(() => container.querySelector(".sleep-ended"), 400);
      expect(video.volume).toBe(0);

      // Press 'k' (playPause -> togglePlay) -> must call sleep.wake(), dismiss .sleep-ended, restore volume, and play!
      const beforePlay = playCount;
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", bubbles: true, cancelable: true }));
      });
      await waitFor(() => !container.querySelector(".sleep-ended"), 400);
      expect(video.volume).toBeGreaterThan(0);
      expect(playCount).toBeGreaterThan(beforePlay);
    } finally {
      window.setTimeout = origSetTimeout;
      sleepTimerCallbacks.length = 0;
      winSpies.forEach((s) => s.mockRestore());
    }
  });
});

// ---------------------------------------------------------------------------
// UI-22: applySubtitleStyleToMpv incorporates deskSubLift and resets cleanly when lift=0
// ---------------------------------------------------------------------------
describe("UI-22: subtitle sub-pos lift preservation", () => {
  test("applySubtitleStyleToMpv preserves deskSubLift across style/delay/tracks updates and resets when lift=0", () => {
    const a = fakeMpv([{ id: 1, type: "sub", lang: "eng", codec: "subrip", selected: true }]);
    applySubtitleStyleToMpv(a.mpv, { ...DEFAULT_SUBTITLE_STYLE, raise: 10 }, 0.2, 13);
    expect(a.set.get("sub-pos")).toBe(77);

    // Changing color or delay while lift=13 keeps sub-pos lifted at 77
    applySubtitleStyleToMpv(a.mpv, { ...DEFAULT_SUBTITLE_STYLE, raise: 10, color: "#FFE45C" }, 0.5, 13);
    expect(a.set.get("sub-pos")).toBe(77);

    // Clamps total raise+lift at 60 (sub-pos >= 40)
    applySubtitleStyleToMpv(a.mpv, { ...DEFAULT_SUBTITLE_STYLE, raise: 50 }, 0, 16);
    expect(a.set.get("sub-pos")).toBe(40);

    // Exiting desk into Mini-Player (lift=0) resets sub-pos to 100 - raise
    applySubtitleStyleToMpv(a.mpv, { ...DEFAULT_SUBTITLE_STYLE, raise: 10 }, 0, 0);
    expect(a.set.get("sub-pos")).toBe(90);
  });

  test("Player TracksBridge keeps sub-pos lifted on mpv tracks events and style updates", async () => {
    const winSpies = stubAppWindow();
    const subPositions: number[] = [];
    let owner = 0;

    mockIPC(
      (cmd, payload) => {
        if (cmd === "mpv_available") return true;
        if (cmd === "mpv_load") {
          owner = (payload as { owner: number }).owner;
          return null;
        }
        if (cmd === "mpv_set") {
          const p = payload as { name: string; value: unknown };
          if (p.name === "sub-pos" && typeof p.value === "number") subPositions.push(p.value);
          return null;
        }
        if (cmd === "mpv_stop" || cmd === "mpv_tune" || cmd === "mpv_command") return null;
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players" || cmd === "subtitles") return [];
        if (cmd === "meta") return { id: "tt0022001", type: "movie", name: "Lift Film", videos: [] };
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, true],
      [keys.meta("movie", "tt0022001"), { id: "tt0022001", type: "movie", name: "Lift Film", videos: [] }],
      [keys.progress("tt0022001"), []],
    ]);

    try {
      await renderWithQuery(
        <Player
          type="movie"
          metaId="tt0022001"
          videoId="tt0022001"
          stream={{ url: "https://media.example.invalid/lift.mkv" }}
        />,
        { qc, router: true, account: "signed-out" },
      );

      await waitFor(() => owner > 0, 800);
      await act(async () => {
        await emit("mpv://property", { name: "duration", data: 600, owner });
        await emit("mpv://property", { name: "pause", data: false, owner });
        await emit("mpv://event", { event: "file-loaded", owner });
        await emit("mpv://event", { event: "playback-restart", owner });
        await emit("mpv://property", { name: "track-list", data: [{ id: 1, type: "sub", lang: "eng", codec: "subrip", selected: true }], owner });
        await tick(20);
      });

      // With desk controls visible (deskSubLift = 13) and raise = 0, TracksBridge sets sub-pos = 87 (NOT 100!)
      expect(subPositions.at(-1)).toBe(87);
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });
});

// ---------------------------------------------------------------------------
// UI-23: Player passes navigableChapters.length so Chapters UI appears for segment-derived chapters
// ---------------------------------------------------------------------------
describe("UI-23: Chapters button shown for synthetic skip-segment chapters", () => {
  test("Player renders Chapters button on HTML5 stream with IntroDB segments and no embedded MKV chapters", async () => {
    const winSpies = stubAppWindow();
    const skipSegs: SkipSegments = {
      intro: { start: 30, end: 120 },
      outro: { start: 1100, end: 1200 },
      recap: null,
      postCredits: null,
    };

    mockIPC(
      (cmd) => {
        if (cmd === "mpv_available") return false;
        if (cmd === "stream_probe") return "https://media.example.invalid/ep1.mp4";
        if (cmd === "skip_segments") return skipSegs;
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players") return [];
        if (cmd === "meta") return { id: "tt0023001", type: "series", name: "Test Show", videos: [] };
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, false],
      [keys.meta("series", "tt0023001"), { id: "tt0023001", type: "series", name: "Test Show", videos: [] }],
      [keys.progress("tt0023001"), []],
      [keys.skipSegments("tt0023001:1:1"), skipSegs],
    ]);

    try {
      const { container } = await renderWithQuery(
        <Player
          type="series"
          metaId="tt0023001"
          videoId="tt0023001:1:1"
          stream={{ url: "https://media.example.invalid/ep1.mp4" }}
        />,
        { qc, router: true, account: "signed-out" },
      );

      await waitFor(() => container.querySelector("video.player-video"), 800);
      const video = container.querySelector<HTMLVideoElement>("video.player-video")!;
      Object.defineProperty(video, "duration", { value: 1200, configurable: true });
      await act(async () => {
        video.dispatchEvent(new Event("loadedmetadata"));
        video.dispatchEvent(new Event("playing"));
      });

      const findChaptersBtn = () =>
        [...container.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Chapters");
      await waitFor(findChaptersBtn, 800);
      expect(findChaptersBtn()).toBeDefined();
    } finally {
      winSpies.forEach((s) => s.mockRestore());
    }
  });
});

// ---------------------------------------------------------------------------
// UI-25: BookmarksPopover role + TV Back & desktop hotkeys
// ---------------------------------------------------------------------------
describe("UI-25: BookmarksPopover role and player keyboard passthrough", () => {
  test("uses role=region when embedded (no onClose), role=dialog when standalone, and never traps TV Back or desktop hotkeys", async () => {
    setTvMode(true);
    let dismissed = 0;
    const actions: string[] = [];

    function Harness({ withClose }: { withClose: boolean }) {
      useDismiss(true, () => dismissed++);
      usePlayerKeyboard(true, (a) => {
        actions.push(a);
        return true;
      }, NOOP);
      return (
        <BookmarksPopover
          videoId="vid-25"
          currentTime={40}
          abLoop={EMPTY_AB_LOOP}
          onSetA={NOOP}
          onSetB={NOOP}
          onClearLoop={NOOP}
          onSeek={NOOP}
          onClose={withClose ? NOOP : undefined}
        />
      );
    }

    const view = await render(<Harness withClose={false} />);
    const pop = view.container.querySelector(".bm-popover")!;
    expect(pop.getAttribute("role")).toBe("region");

    const setABtn = view.container.querySelector<HTMLButtonElement>(".bm-loop-btn")!;
    setABtn.focus();

    // TV Back dismisses top layer instead of getting blocked by nested role="dialog"
    await press("Backspace", setABtn);
    expect(dismissed).toBe(1);

    // Standalone with onClose has role="dialog" yet still allows desktop player hotkeys (e.g. 'k')
    setTvMode(false);
    await view.rerender(<Harness withClose={true} />);
    expect(view.container.querySelector(".bm-popover")?.getAttribute("role")).toBe("dialog");
    const btn2 = view.container.querySelector<HTMLButtonElement>(".bm-loop-btn")!;
    btn2.focus();
    await press("k", btn2);
    expect(actions).toContain("playPause");
  });
});

// ---------------------------------------------------------------------------
// UI-26: useSubtitleSyncKeys and Player capture keys respect Settings and modal dialogs
// ---------------------------------------------------------------------------
describe("UI-26: quick-adjust and Player capture hotkeys blocked by Settings and modal dialogs", () => {
  test("useSubtitleSyncKeys ignores hotkeys when Settings or a modal dialog is open", async () => {
    const onSpeed = mock(NOOP);
    const onSubDelay = mock(NOOP);
    const onSeek = mock(NOOP);
    const onToggleShortcuts = mock(NOOP);

    function Harness() {
      useSubtitleSyncKeys({
        speed: 1,
        subDelay: 0,
        duration: 600,
        onSpeedChange: onSpeed,
        onSubDelayChange: onSubDelay,
        onSeek,
        onToggleShortcuts,
      });
      return null;
    }

    await render(<Harness />);

    // Open Settings -> all quick-adjust keys must be ignored
    await act(async () => openSettings("general"));
    for (const [key, init] of [["]", {}], ["h", {}], ["5", {}], ["?", { shiftKey: true }]] as const) {
      await act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init })));
    }
    expect(onSpeed).not.toHaveBeenCalled();
    expect(onSubDelay).not.toHaveBeenCalled();
    expect(onSeek).not.toHaveBeenCalled();
    expect(onToggleShortcuts).not.toHaveBeenCalled();

    // Close Settings, open a modal [role="dialog"] -> still ignored
    await act(async () => closeSettings());
    const modal = document.createElement("div");
    modal.setAttribute("role", "dialog");
    const btn = document.createElement("button");
    modal.appendChild(btn);
    document.body.appendChild(modal);
    try {
      btn.focus();
      await act(async () => void btn.dispatchEvent(new KeyboardEvent("keydown", { key: "]", bubbles: true, cancelable: true })));
      await act(async () => void btn.dispatchEvent(new KeyboardEvent("keydown", { key: "g", bubbles: true, cancelable: true })));
      expect(onSpeed).not.toHaveBeenCalled();
      expect(onSubDelay).not.toHaveBeenCalled();
    } finally {
      modal.remove();
    }

    // With no modal/Settings open, keys work again
    await act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "]", bubbles: true, cancelable: true })));
    expect(onSpeed).toHaveBeenCalledTimes(1);
  });

  test("Player capture handler ignores b / Shift+B / Shift+I while Settings or a modal dialog is open", async () => {
    const winSpies = stubAppWindow();
    mockIPC(
      (cmd) => {
        if (cmd === "mpv_available") return false;
        if (cmd === "stream_probe") return "https://media.example.invalid/keys.mp4";
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players") return [];
        if (cmd === "meta") return { id: "tt0026001", type: "movie", name: "Keys Film", videos: [] };
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, false],
      [keys.meta("movie", "tt0026001"), { id: "tt0026001", type: "movie", name: "Keys Film", videos: [] }],
      [keys.progress("tt0026001"), []],
    ]);

    try {
      const { container } = await renderWithQuery(
        <Player
          type="movie"
          metaId="tt0026001"
          videoId="tt0026001"
          stream={{ url: "https://media.example.invalid/keys.mp4" }}
        />,
        { qc, router: true, account: "signed-out" },
      );
      await waitFor(() => container.querySelector("video.player-video"), 800);
      const video = container.querySelector<HTMLVideoElement>("video.player-video")!;
      Object.defineProperty(video, "duration", { value: 600, configurable: true });
      Object.defineProperty(video, "currentTime", { value: 60, writable: true, configurable: true });
      await act(async () => {
        video.dispatchEvent(new Event("loadedmetadata"));
        video.dispatchEvent(new Event("playing"));
      });

      await act(async () => openSettings("general"));
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "b", bubbles: true, cancelable: true }));
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "B", shiftKey: true, bubbles: true, cancelable: true }));
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "I", shiftKey: true, bubbles: true, cancelable: true }));
      });
      expect(bookmarksForVideo("tt0026001")).toHaveLength(0);
      expect(container.querySelector(".stats-overlay")).toBeNull();
      expect(container.querySelector(".dk-pl-loop-pill")).toBeNull();
    } finally {
      closeSettings();
      winSpies.forEach((s) => s.mockRestore());
    }
  });
});

// ---------------------------------------------------------------------------
// UI-27: OptionsOverlay non-modal guards & bubble-phase Space/Enter propagation
// ---------------------------------------------------------------------------
describe("UI-27: OptionsOverlay keyboard guards and child Space/Enter delivery", () => {
  test("non-modal beside overlay does not hijack keys outside root or during menus/Settings, and delivers Enter/Space to child before stopping window bubble", async () => {
    let childEnterCalls = 0;
    let windowEnterCalls = 0;
    const onWindowKey = (e: KeyboardEvent) => {
      if (e.key === "Enter" || e.key === " ") windowEnterCalls++;
    };
    window.addEventListener("keydown", onWindowKey);

    const columns: OptionColumn[] = [
      {
        title: "Subtitles",
        options: [],
        onSelect: NOOP,
        content: (
          <button
            type="button"
            className="fake-select-trigger"
            onKeyDown={(e) => {
              if (e.key === "Enter" || e.key === " ") childEnterCalls++;
            }}
          >
            Font Trigger
          </button>
        ),
      },
    ];

    try {
      const { container } = await render(
        <div>
          <button type="button" className="outside-btn">Outside</button>
          <OptionsOverlay open beside media={null} columns={columns} onClose={NOOP} />
        </div>,
      );

      // 1. Focus outside non-modal overlay -> ArrowDown must NOT be hijacked
      const outside = container.querySelector<HTMLButtonElement>(".outside-btn")!;
      outside.focus();
      const outsideArrow = new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true });
      await act(async () => void outside.dispatchEvent(outsideArrow));
      expect(outsideArrow.defaultPrevented).toBe(false);

      // 2. Focus child inside overlay -> Enter reaches child React onKeyDown, yet stops before window bubble listener!
      const trigger = container.querySelector<HTMLButtonElement>(".fake-select-trigger")!;
      trigger.focus();
      await act(async () => {
        trigger.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
        trigger.dispatchEvent(new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true }));
      });
      expect(childEnterCalls).toBe(2);
      expect(windowEnterCalls).toBe(0);

      // 3. When [role="menu"] is open, ArrowDown inside overlay is ignored
      const menu = document.createElement("div");
      menu.setAttribute("role", "menu");
      document.body.appendChild(menu);
      try {
        const menuArrow = new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true });
        await act(async () => void trigger.dispatchEvent(menuArrow));
        expect(menuArrow.defaultPrevented).toBe(false);
      } finally {
        menu.remove();
      }
    } finally {
      window.removeEventListener("keydown", onWindowKey);
    }
  });
});

// ---------------------------------------------------------------------------
// UI-28: Scrubber guards non-finite duration seeks and repaints playhead/buffered on resize while paused
// ---------------------------------------------------------------------------
describe("UI-28: Scrubber finite duration guard and ResizeObserver repaint", () => {
  test("does not invoke onSeek for Infinity/NaN duration, and repaints knob/buffered on ResizeObserver while paused", async () => {
    const roCallbacks: Array<() => void> = [];
    const OrigRO = globalThis.ResizeObserver;
    class MockRO {
      constructor(cb: ResizeObserverCallback) {
        roCallbacks.push(() => cb([], this as unknown as ResizeObserver));
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    }
    (globalThis as unknown as { ResizeObserver: unknown }).ResizeObserver = MockRO;

    try {
      // 1. Live stream with Infinity duration must not call onSeek with Infinity/NaN
      const liveMedia = new FakeMedia(Number.POSITIVE_INFINITY);
      const seeks: number[] = [];
      const liveView = await render(<Scrubber media={liveMedia} onSeek={(t) => seeks.push(t)} />);
      const liveBar = liveView.container.querySelector<HTMLDivElement>(".scrubber")!;
      liveBar.getBoundingClientRect = () =>
        ({ left: 0, top: 0, right: 400, bottom: 20, width: 400, height: 20, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
      liveBar.setPointerCapture = NOOP;

      await act(async () => {
        liveBar.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, pointerId: 1, clientX: 200 }));
        liveBar.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, button: 0, pointerId: 1, clientX: 200 }));
      });
      expect(seeks).toEqual([]);
      await liveView.unmount();

      // 2. Paused media at 50% (100/200s): ResizeObserver updates knob and buffered transforms
      const media = new FakeMedia(200);
      media.paused = true;
      media.currentTime = 100;
      media.buffered = { length: 1, start: () => 50, end: () => 150 } as unknown as TimeRanges;

      let width = 400;
      const view = await render(<Scrubber media={media} onSeek={NOOP} />);
      const bar = view.container.querySelector<HTMLDivElement>(".scrubber")!;
      bar.getBoundingClientRect = () =>
        ({ left: 0, top: 0, right: width, bottom: 20, width, height: 20, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;

      // Trigger initial resize measurement at width = 400
      await act(async () => roCallbacks.forEach((fn) => fn()));
      const knob = view.container.querySelector<HTMLDivElement>(".scrubber-knob")!;
      const buffered = view.container.querySelector<HTMLDivElement>(".scrubber-buffered")!;
      expect(knob.style.translate).toBe("200px 0");
      expect(buffered.style.transform).toBe("translate3d(100px, 0, 0) scaleX(0.5)");

      // Resize bar to 800px while paused -> knob & buffered immediately repaint!
      width = 800;
      await act(async () => roCallbacks.forEach((fn) => fn()));
      expect(knob.style.translate).toBe("400px 0");
      expect(buffered.style.transform).toBe("translate3d(200px, 0, 0) scaleX(0.5)");
    } finally {
      (globalThis as unknown as { ResizeObserver: unknown }).ResizeObserver = OrigRO;
    }
  });
});

// ---------------------------------------------------------------------------
// UI-29: useProgressSaver returns save promise and invalidates queries only in .finally(...)
// ---------------------------------------------------------------------------
describe("UI-29: useProgressSaver waits for saveProgress commit before invalidating queries", () => {
  test("invalidates progress/continue/history only after api.saveProgress resolves on unmount", async () => {
    let resolveSave!: () => void;
    const saveSpy = spyOn(api, "saveProgress").mockImplementation(
      () => new Promise<void>((r) => {
        resolveSave = r;
      }),
    );
    const invalidated: unknown[][] = [];
    const invSpy = spyOn(queryClient, "invalidateQueries").mockImplementation((opts) => {
      if (opts?.queryKey) invalidated.push([...opts.queryKey]);
      return Promise.resolve();
    });

    const media = new FakeMedia(1000);
    media.currentTime = 250;
    const meta = { id: "tt0029001", type: "movie" as const, name: "Save Film" };
    const state = { status: "ready" as const, stream: { url: "https://media.example.invalid/f.mp4" }, url: "https://media.example.invalid/f.mp4" };

    function Harness() {
      const ref = useRef<MediaLike | null>(media);
      useProgressSaver({ media: ref, meta, type: "movie", metaId: "tt0029001", videoId: "tt0029001", state });
      return null;
    }

    try {
      const view = await render(<Harness />);
      await view.unmount();

      // saveProgress is still pending -> queries MUST NOT have been invalidated yet!
      expect(saveSpy).toHaveBeenCalledTimes(1);
      expect(invalidated).toEqual([]);

      // Resolve SQLite commit -> now queries invalidate
      await act(async () => {
        resolveSave();
        await tick(10);
      });
      expect(invalidated).toEqual([keys.progress("tt0029001"), keys.continue, keys.history]);
    } finally {
      saveSpy.mockRestore();
      invSpy.mockRestore();
    }
  });
});

// ---------------------------------------------------------------------------
// UI-30: SubtitleSettings Stepper resets heldFired on bound disable or pointerleave
// ---------------------------------------------------------------------------
describe("UI-30: Stepper heldFired reset on max bound and pointerleave", () => {
  test("first single click after holding + to max or pointerleave is never swallowed", async () => {
    const changes: number[] = [];

    function Harness() {
      const [val, setVal] = useState(90);
      return (
        <Stepper
          value={val}
          step={10}
          min={50}
          max={100}
          format={(v) => `${v}%`}
          label="Size"
          onChange={(v) => {
            changes.push(v);
            setVal(v);
          }}
        />
      );
    }

    const { container } = await render(<Harness />);
    const less = container.querySelector<HTMLButtonElement>('button[aria-label="Less size"]')!;
    const more = container.querySelector<HTMLButtonElement>('button[aria-label="More size"]')!;

    // 1. Hold + past 350ms until it hits max=100 (disabling +)
    await act(async () => {
      more.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
      await new Promise((r) => setTimeout(r, 460));
    });
    expect(more.disabled).toBe(true);
    expect(changes).toContain(100);

    // Next single click on - must work on the FIRST click!
    const beforeLess = changes.length;
    await click(less);
    expect(changes.length).toBe(beforeLess + 1);
    expect(changes.at(-1)).toBe(90);

    // 2. Hold - past 350ms and leave via pointerout (React onPointerLeave) / pointercancel -> next single click on + works immediately
    await act(async () => {
      less.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
      await new Promise((r) => setTimeout(r, 380));
      less.dispatchEvent(new PointerEvent("pointerout", { bubbles: true, relatedTarget: document.body }));
    });
    const beforeMore = changes.length;
    await click(more);
    expect(changes.length).toBe(beforeMore + 1);

    await act(async () => {
      less.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
      await new Promise((r) => setTimeout(r, 380));
      less.dispatchEvent(new PointerEvent("pointercancel", { bubbles: true }));
    });
    const beforeLess2 = changes.length;
    await click(less);
    expect(changes.length).toBe(beforeLess2 + 1);
  });
});

// ---------------------------------------------------------------------------
// UI-31: MpvMedia pause() updates stamp & playbackRate freezes time/stamp + emits ratechange
// ---------------------------------------------------------------------------
describe("UI-31: MpvMedia pause interpolation and playbackRate setter", () => {
  test("pause() does not double-count elapsed time, and playbackRate validates, freezes time, and emits ratechange", async () => {
    let now = 10_000;
    const nowSpy = spyOn(performance, "now").mockImplementation(() => now);
    const sets: Array<{ name: string; value: unknown }> = [];

    mockIPC(
      (cmd, payload) => {
        if (cmd === "mpv_load") return null;
        if (cmd === "mpv_set") {
          const p = payload as { name: string; value: unknown };
          sets.push({ name: p.name, value: p.value });
          return null;
        }
        return null;
      },
      { shouldMockEvents: true },
    );

    try {
      const mpv = new MpvMedia();
      const unlisten = await mpv.attach();
      mpv.load("https://media.example.invalid/film.mkv", 0);
      await tick(20);

      // Drive into playing state at t = 10s, rate = 2x, now = 10_000
      await emit("mpv://property", { name: "duration", data: 600 });
      await emit("mpv://property", { name: "pause", data: false });
      await emit("mpv://property", { name: "time-pos", data: 10 });

      const rateChanges: number[] = [];
      mpv.addEventListener("ratechange", () => rateChanges.push(mpv.playbackRate));

      // Invalid playback rates are rejected cleanly without mutating or emitting
      mpv.playbackRate = 0;
      mpv.playbackRate = -1;
      mpv.playbackRate = Number.NaN;
      mpv.playbackRate = Number.POSITIVE_INFINITY;
      expect(mpv.playbackRate).toBe(1);
      expect(rateChanges).toEqual([]);

      // Advance 2s at 1x -> t = 12s, then switch to 2x -> freezes time at 12s and emits ratechange!
      now = 12_000;
      mpv.playbackRate = 2;
      expect(mpv.playbackRate).toBe(2);
      expect(rateChanges).toEqual([2]);
      expect(sets.at(-1)).toEqual({ name: "speed", value: 2 });
      expect(mpv.currentTime).toBeCloseTo(12, 3);

      // Advance 3s at 2x -> t = 18s, then pause() -> must NOT double-count (+6s again) before mpv replies pause=true!
      now = 15_000;
      mpv.pause();
      expect(mpv.currentTime).toBeCloseTo(18, 3);

      // Simulate 50ms IPC roundtrip before mpv confirms pause=true
      now = 15_050;
      await emit("mpv://property", { name: "pause", data: true });
      expect(mpv.currentTime).toBeCloseTo(18.1, 2);

      unlisten();
    } finally {
      nowSpy.mockRestore();
    }
  });
});

// ---------------------------------------------------------------------------
// UI-32: useSource partial-to-full merge caps newly appended candidates, not already-failed kept attempts
// ---------------------------------------------------------------------------
describe("UI-32: useSource partial-to-full failover after 5 failed partial candidates", () => {
  test("appends fresh full-answer candidates after 5 partial failures instead of stalling in failed state", async () => {
    const makeRanked = (addon: string, label: string, stream: Stream): RankedStream => ({
      addon,
      label,
      stream,
      quality: {
        resolution: 1080,
        hdr: false,
        dolbyVision: false,
        lowQualitySource: false,
        direct: !!stream.url,
        languages: [],
        tags: [],
      },
    });
    const partialStreams: RankedStream[] = Array.from({ length: 5 }, (_, i) =>
      makeRanked("FastDeadAddon", `Dead ${i + 1}`, { ytId: "INVALID!" }), // resolves synchronously to "unsupported", failing immediately
    );
    const fullStreams: RankedStream[] = [
      ...partialStreams,
      makeRanked("SlowHealthyAddon", "Healthy 1080p", { url: "https://media.example.invalid/healthy.mkv" }),
    ];

    const qc = makeQueryClient([
      [keys.downloads, []],
      [keys.progress("tt0032001"), []],
      [keys.meta("movie", "tt0032001"), { id: "tt0032001", type: "movie", name: "Merge Film", videos: [] }],
      [keys.settings, { maxResolution: "4k", preferHdr: true, preferDolbyVision: false, preferOriginalAudio: false }],
      [keys.streamsPartial("movie", "tt0032001"), { streams: partialStreams, failed: [], waiting: [] }],
    ]);

    let latest!: ReturnType<typeof useSource>;
    function Probe() {
      latest = useSource("movie", "tt0032001", "tt0032001", undefined, undefined, NOOP);
      return null;
    }

    await renderWithQuery(<Probe />, { qc });

    // All 5 partial candidates fail -> state reaches "failed"
    await waitFor(() => latest.state.status === "failed", 800);
    expect(latest.attempt).toBe(4);

    // Slower healthy add-on finishes and delivers full answer -> fresh candidate is appended & becomes ready!
    await act(async () => {
      qc.setQueryData(keys.streams("movie", "tt0032001"), {
        streams: fullStreams,
        failed: [],
        asked: ["FastDeadAddon", "SlowHealthyAddon"],
      });
    });

    await waitFor(() => latest.state.status === "ready", 800);
    expect(latest.state.status === "ready" && latest.state.url).toBe("https://media.example.invalid/healthy.mkv");
  });
});

// ---------------------------------------------------------------------------
// UI-33: SkipSegments hides credits skip once playback passes postCredits.start
// ---------------------------------------------------------------------------
describe("UI-33: SkipSegments mid-credits guard", () => {
  test("shows Skip to Post-Credits Scene before postCredits.start and hides it once passed so Skip never rewinds", async () => {
    const media = new FakeMedia(2700);
    media.paused = false;
    const seeks: number[] = [];
    const segs: SkipSegments = {
      intro: null,
      recap: null,
      outro: { start: 2400, end: 2600 },
      postCredits: { start: 2430, end: 2480 },
    };

    const qc = makeQueryClient([[keys.skipSegments("tt0033001"), segs]]);
    let latest!: { active: ActiveSkip | null; skipActive: () => void };

    function Harness() {
      latest = useSkipSegments({
        videoId: "tt0033001",
        started: true,
        autoSkip: { intro: false, recap: false },
        autoSkipDelay: 0,
        media,
        preferFile: false,
        seekTo: (t) => seeks.push(t),
        onAutoSkipped: NOOP,
        online: true,
      });
      return null;
    }

    await renderWithQuery(<Harness />, { qc });

    // Before postCredits.start (2410 < 2430 - 2): credits skip active and seeks forward to 2430.05
    media.currentTime = 2410;
    await act(async () => media.emit("timeupdate"));
    expect(latest.active?.kind).toBe("credits");
    await act(async () => latest.skipActive());
    expect(seeks).toEqual([2430.05]);

    // Within MIN_LEFT of postCredits.start (2429): hidden
    media.currentTime = 2429;
    await act(async () => media.emit("timeupdate"));
    expect(latest.active).toBeNull();

    // During mid-credits scene (2450) and after it inside outro (2500): hidden (never rewinds!)
    media.currentTime = 2450;
    await act(async () => media.emit("timeupdate"));
    expect(latest.active).toBeNull();

    media.currentTime = 2500;
    await act(async () => media.emit("timeupdate"));
    expect(latest.active).toBeNull();
  });
});
