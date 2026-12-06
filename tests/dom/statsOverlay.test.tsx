import { afterEach, beforeEach, describe, expect, jest, test } from "bun:test";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { MpvMedia, type MediaLike } from "../../src/components/player/mpvMedia";
import { StatsOverlay } from "../../src/components/player/StatsOverlay";
import type { PlaybackStatsSnapshot } from "../../src/lib/playback/statsHud";
import { advanceTimers, click, flushMicrotasks, render, waitFor } from "./render";

const property = (name: string, data: unknown) => emit("mpv://property", { name, data });
const mpvEvent = (event: string) => emit("mpv://event", { event });

function makeHtmlVideo(opts: {
  width?: number;
  height?: number;
  currentTime?: number;
  duration?: number;
  bufferedEnd?: number;
  playbackRate?: number;
  readyState?: number;
  paused?: boolean;
  dropped?: number;
  total?: number;
} = {}): MediaLike {
  const target = new EventTarget();
  const buffered = {
    length: opts.bufferedEnd != null ? 1 : 0,
    start: () => 0,
    end: () => opts.bufferedEnd ?? 0,
  } as TimeRanges;
  return Object.assign(target, {
    videoWidth: opts.width ?? 1920,
    videoHeight: opts.height ?? 1080,
    currentTime: opts.currentTime ?? 30,
    duration: opts.duration ?? 3600,
    paused: opts.paused ?? false,
    ended: false,
    readyState: opts.readyState ?? 4,
    buffered,
    volume: 1,
    muted: false,
    playbackRate: opts.playbackRate ?? 1,
    play: async () => {},
    pause: () => {},
    getVideoPlaybackQuality: () => ({
      droppedVideoFrames: opts.dropped ?? 0,
      totalVideoFrames: opts.total ?? 1000,
    }),
  }) as unknown as MediaLike;
}

describe("StatsOverlay", () => {
  const originalClipboard = navigator.clipboard;

  afterEach(() => {
    jest.useRealTimers();
    clearMocks();
    Object.defineProperty(navigator, "clipboard", {
      value: originalClipboard,
      configurable: true,
      writable: true,
    });
  });

  test("renders nothing and performs zero polling when closed", async () => {
    jest.useFakeTimers();
    let polls = 0;
    const fakeMedia = Object.assign(new EventTarget(), {
      currentTime: 0,
      duration: 100,
      paused: false,
      ended: false,
      readyState: 4,
      buffered: { length: 0, start: () => 0, end: () => 0 } as TimeRanges,
      volume: 1,
      muted: false,
      playbackRate: 1,
      play: async () => {},
      pause: () => {},
      getStatsSnapshot: async (): Promise<PlaybackStatsSnapshot> => {
        polls++;
        return { engine: "mpv", width: 1920, height: 1080 };
      },
    }) as unknown as MediaLike;

    const { container } = await render(
      <StatsOverlay open={false} media={fakeMedia} onClose={() => {}} pollMs={100} />,
    );

    expect(container.innerHTML).toBe("");
    await advanceTimers(140);
    expect(polls).toBe(0);
  });

  test("displays HTML5 video telemetry, sparkline, and amber dropped-frame warning strictly above 1%", async () => {
    const warnVideo = makeHtmlVideo({
      width: 1920,
      height: 1080,
      currentTime: 30,
      bufferedEnd: 52.5,
      playbackRate: 1.25,
      readyState: 4,
      dropped: 25,
      total: 1000,
    });

    const { container, rerender } = await render(
      <StatsOverlay
        open
        media={warnVideo}
        onClose={() => {}}
        sourceInfo={{ kind: "http", label: "Direct 1080p", throughputBps: 4_500_000 }}
      />,
    );

    await waitFor(() => container.textContent?.includes("1920 × 1080 (1080p)"));

    expect(container.querySelector(".stats-overlay-badge")?.textContent).toBe("HTML5");
    expect(container.textContent).toContain("HTTP · Direct 1080p");
    expect(container.textContent).toContain("1920 × 1080 (1080p)");
    expect(container.textContent).toContain("25 (2.5%)");
    expect(container.textContent).toContain("22.5 s");
    expect(container.textContent).toContain("4.5 MB/s");
    expect(container.textContent).toContain("1.25× · Ready (4/4)");

    const warnCell = container.querySelector('.stats-overlay-val[data-warn="true"]');
    expect(warnCell?.textContent).toBe("25 (2.5%)");
    expect(container.querySelector(".stats-overlay-spark-line")?.getAttribute("d")).toContain("M");

    // Healthy drop rate (0.5%) must NOT carry data-warn="true"
    const healthyVideo = makeHtmlVideo({ dropped: 5, total: 1000 });
    await rerender(<StatsOverlay open media={healthyVideo} onClose={() => {}} />);
    await waitFor(() => container.textContent?.includes("5 (0.5%)"));
    expect(container.querySelector('.stats-overlay-val[data-warn="true"]')).toBeNull();
  });

  describe("with real MpvMedia.getStatsSnapshot()", () => {
    const propResponses: Record<string, unknown> = {
      "video-params": { w: 3840, h: 2160, colormatrix: "bt.2020-ncl", primaries: "bt.2020", gamma: "pq" },
      "estimated-vf-fps": 23.976,
      "container-fps": 23.976,
      "video-codec": "hevc",
      "hwdec-current": "d3d11va",
      "frame-drop-count": 1,
      "decoder-frame-drop-count": 0,
      "audio-codec-name": "eac3",
      "audio-params": { samplerate: 48000, "channel-count": 8 },
      "demuxer-cache-duration": 18.5,
      "cache-speed": 8_400_000,
      "video-bitrate": 24_000_000,
      "audio-bitrate": 768_000,
    };
    let propertyQueries = 0;

    beforeEach(() => {
      propertyQueries = 0;
      mockIPC((cmd, args) => {
        if (cmd === "mpv_command") {
          const list = (args as { args: unknown[] }).args;
          if (list[0] === "get_property" && typeof list[1] === "string") {
            propertyQueries++;
            return propResponses[list[1]];
          }
        }
        return undefined;
      }, { shouldMockEvents: true });
    });

    test("polls live mpv properties while open and stops immediately when closed", async () => {
      jest.useFakeTimers();
      const mpv = new MpvMedia();
      await mpv.attach();
      mpv.load("http://127.0.0.1:1/test.mkv");
      await flushMicrotasks();
      await mpvEvent("file-loaded");
      await mpvEvent("playback-restart");
      await property("duration", 7200);
      await property("time-pos", 120);
      await property("pause", false);
      await property("file-format", "matroska,webm");
      await property("track-list", [
        { id: 1, type: "video", codec: "hevc", selected: true },
        { id: 2, type: "audio", codec: "eac3", "codec-profile": "Dolby Atmos", "demux-channel-count": 8, selected: true },
      ]);

      const { container, rerender } = await render(
        <StatsOverlay
          open
          media={mpv}
          onClose={() => {}}
          pollMs={100}
          sourceInfo={{ kind: "torrent", label: "4K HDR", audioDelay: 0.05, subDelay: -0.1, cropMode: "Auto" }}
        />,
      );

      await flushMicrotasks();
      expect(container.textContent).toContain("3840 × 2160 (4K)");

      expect(container.querySelector(".stats-overlay-badge")?.textContent).toBe("mpv");
      expect(container.textContent).toContain("Torrent · 4K HDR");
      expect(container.textContent).toContain("3840 × 2160 (4K)");
      expect(container.textContent).toContain("HEVC · 23.98 fps");
      expect(container.textContent).toContain("HW (d3d11va)");
      expect(container.textContent).toContain("HDR10 · BT.2020");
      expect(container.textContent).toContain("Dolby Atmos · 7.1 · 48 kHz");
      expect(container.textContent).toContain("24.0 Mbps · 768 kbps aud");
      expect(container.textContent).toContain("18.5 s");
      expect(container.textContent).toContain("8.4 MB/s");
      expect(container.textContent).toContain("A +0.05s · S -0.10s · Auto");
      expect(container.querySelector(".stats-overlay-spark")?.getAttribute("data-mode")).toBe("throughput");

      const queriesWhileOpen = propertyQueries;
      expect(queriesWhileOpen).toBeGreaterThan(0);

      // Close HUD and confirm zero further polling occurs
      await rerender(<StatsOverlay open={false} media={mpv} onClose={() => {}} pollMs={100} />);
      expect(container.innerHTML).toBe("");
      const afterClose = propertyQueries;
      await advanceTimers(150);
      expect(propertyQueries).toBe(afterClose);
    });
  });

  test("copy button copies strictly redacted diagnostics and shows Copied state; close button works without bubbling", async () => {
    let copiedText = "";
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: async (text: string) => {
          copiedText = text;
        },
      },
      configurable: true,
      writable: true,
    });

    let parentClicks = 0;
    let closed = 0;
    const video = makeHtmlVideo({ width: 3840, height: 2160, bufferedEnd: 48, currentTime: 30 });

    const { container } = await render(
      <div onClick={() => parentClicks++}>
        <StatsOverlay
          open
          media={video}
          onClose={() => closed++}
          sourceInfo={{
            kind: "http",
            label: "https://private.example.invalid/stream.mkv?token=secret999 203.0.113.50",
          }}
        />
      </div>,
    );

    await waitFor(() => container.textContent?.includes("3840 × 2160 (4K)"));

    // Label rendered in UI is also redacted
    expect(container.textContent).not.toContain("private.example.invalid");
    expect(container.textContent).not.toContain("secret999");
    expect(container.textContent).not.toContain("203.0.113.50");

    // Clicking inside the card does not bubble to video surface
    const card = container.querySelector(".stats-overlay");
    await click(card);
    expect(parentClicks).toBe(0);

    // Click Copy button
    const copyBtn = container.querySelector<HTMLButtonElement>(".stats-overlay-copy");
    expect(copyBtn).not.toBeNull();
    await click(copyBtn);
    await waitFor(() => copyBtn?.getAttribute("data-state") === "copied");
    expect(copyBtn?.textContent).toContain("Copied");
    expect(copiedText).toContain("Polarity Playback Diagnostics");
    expect(copiedText).toContain("3840 × 2160 (4K)");
    expect(copiedText).not.toContain("private.example.invalid");
    expect(copiedText).not.toContain("secret999");
    expect(copiedText).not.toContain("203.0.113.50");
    expect(copiedText).toContain("[redacted-url]");
    expect(copiedText).toContain("[redacted-ip]");
    expect(parentClicks).toBe(0);

    // Click Close button
    const closeBtn = container.querySelector<HTMLButtonElement>(".stats-overlay-close");
    expect(closeBtn).not.toBeNull();
    await click(closeBtn);
    expect(closed).toBe(1);
    expect(parentClicks).toBe(0);
  });

  test("resets rolling dropped-frame baseline when next episode loads on reused mpv media", async () => {
    jest.useFakeTimers();
    let currentSnap: PlaybackStatsSnapshot = {
      engine: "mpv",
      width: 1920,
      height: 1080,
      fps: 60,
      droppedFrames: 10,
      decoderDroppedFrames: 0,
      duration: 1440,
      paused: false,
      playbackRate: 1,
    };

    const reusedMpvLike = Object.assign(new EventTarget(), {
      currentTime: 20,
      duration: 1440,
      paused: false,
      ended: false,
      readyState: 4,
      buffered: { length: 0, start: () => 0, end: () => 0 } as TimeRanges,
      volume: 1,
      muted: false,
      playbackRate: 1,
      play: async () => {},
      pause: () => {},
      getStatsSnapshot: async () => ({ ...currentSnap }),
    }) as unknown as MediaLike;

    const { container } = await render(
      <StatsOverlay open media={reusedMpvLike} onClose={() => {}} pollMs={100} />,
    );

    await flushMicrotasks();
    expect(container.textContent).toContain("1920 × 1080 (1080p)");

    // Episode 1 drops many frames -> rolling drop rate > 1% sets data-warn="true" (needs >=10 observed frames at 60fps = 2 polls of 100ms)
    currentSnap = { ...currentSnap, droppedFrames: 25 };
    await advanceTimers(100);
    await advanceTimers(100);
    expect(container.querySelector('.stats-overlay-val[data-warn="true"]')).not.toBeNull();

    // Episode 2 loads on the SAME media instance with a new duration and steady drops -> baseline resets, warning clears
    currentSnap = { ...currentSnap, droppedFrames: 25, duration: 2700 };
    await advanceTimers(100);
    expect(container.querySelector('.stats-overlay-val[data-warn="true"]')).toBeNull();

    // Episode 2 drops frames again -> warning returns
    currentSnap = { ...currentSnap, droppedFrames: 45, duration: 2700 };
    await advanceTimers(100);
    await advanceTimers(100);
    expect(container.querySelector('.stats-overlay-val[data-warn="true"]')).not.toBeNull();

    // Episode 3 loads with the same duration (2700s) but mpv resets frame-drop-count below baseline -> baseline resets, warning clears
    currentSnap = { ...currentSnap, droppedFrames: 1, duration: 2700 };
    await advanceTimers(100);
    expect(container.querySelector('.stats-overlay-val[data-warn="true"]')).toBeNull();
  });
});
