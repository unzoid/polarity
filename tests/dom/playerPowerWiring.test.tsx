import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { act } from "react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { MoreMenuItems, PlayerMenuButton } from "../../src/components/shared/player/playerUi";
import type { MediaLike, MpvChapter } from "../../src/components/player/mpvMedia";
import { DeskPlayerChrome, type DeskPlayerChromeProps } from "../../src/desk/DeskPlayerChrome";
import { DeskPlayerSheets, type DeskPlayerSheetsProps, type DeskSheetKind } from "../../src/desk/DeskPlayerSheets";
import { appWindow } from "../../src/lib/platform/window";
import { resetBookmarksStore, bookmarksForVideo, type AbLoopState, type VideoBookmark } from "../../src/lib/playback/bookmarks";
import { addToQueue, clearQueue, forgetPlayQueue, getPlayQueue, setPlayQueueSpace } from "../../src/lib/playback/playQueue";
import { clearStoredVideoAdjust, DEFAULT_VIDEO_ADJUST, type VideoAdjust } from "../../src/lib/playback/videoFilters";
import { keys } from "../../src/lib/net";
import { useRouter, type Route } from "../../src/lib/router";
import { Player } from "../../src/screens/Player";
import { makeQueryClient, renderWithQuery } from "./helpers";
import { byText, click, render, tick, unmountRendered, waitFor } from "./render";

const QUEUE_SPACE = "dom-player-power-wiring";

class FakeMedia extends EventTarget implements MediaLike {
  currentTime = 0;
  duration = 600;
  paused = false;
  ended = false;
  volume = 1;
  muted = false;
  playbackRate = 1;
  readyState = 4;
  buffered = { length: 1, start: () => 0, end: () => 300 } as unknown as TimeRanges;
  play() {
    this.paused = false;
    return Promise.resolve();
  }
  pause() {
    this.paused = true;
  }
}

const NOOP = () => {};

function baseChromeProps(overrides: Partial<DeskPlayerChromeProps> = {}): DeskPlayerChromeProps {
  return {
    type: "movie",
    metaId: "tt1234567",
    title: "Solaris",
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

function baseSheetsProps(overrides: Partial<DeskPlayerSheetsProps> = {}): DeskPlayerSheetsProps {
  return {
    media: new FakeMedia(),
    options: null,
    instant: true,
    onClose: NOOP,
    speeds: [0.5, 1, 1.5, 2],
    rate: 1,
    onRate: NOOP,
    speedLabel: (r) => `${r}x`,
    type: "movie",
    sleepChoice: "off",
    onSleepChoice: NOOP,
    audioOptions: [{ id: "default", label: "Default" }],
    audioValue: "default",
    onSelectAudio: NOOP,
    canAudioSettings: false,
    audioSettingsOpen: false,
    onToggleAudioSettings: NOOP,
    audioDelay: 0,
    onAudioDelay: NOOP,
    subOptions: [{ id: "off", label: "Off" }],
    subValue: "off",
    onSelectSub: NOOP,
    subsLoading: false,
    subSettingsOpen: false,
    onToggleSubSettings: NOOP,
    subStyle: {
      size: 100,
      color: "#ffffff",
      outline: "medium",
      background: "none",
      font: "sans",
      raise: 0,
    },
    onSubStyleChange: NOOP,
    subDelay: 0,
    onSubDelay: NOOP,
    secondSubtitles: false,
    canPosition: false,
    local: false,
    seasonGroups: [],
    onSeason: NOOP,
    episodes: [],
    playing: "tt1234567",
    progress: new Map(),
    still: () => undefined,
    onPlayEpisode: NOOP,
    folderItems: [],
    shuffling: false,
    onToggleShuffle: NOOP,
    sourceFilters: {} as DeskPlayerSheetsProps["sourceFilters"],
    hiddenSources: 0,
    sourceOptions: [],
    onSelectSource: NOOP,
    canParty: false,
    partyPanel: null,
    ...overrides,
  };
}

beforeEach(() => {
  localStorage.clear();
  resetBookmarksStore();
  clearStoredVideoAdjust();
  setPlayQueueSpace(QUEUE_SPACE);
  clearQueue();
});

afterEach(async () => {
  await unmountRendered();
  clearQueue();
  forgetPlayQueue(QUEUE_SPACE);
  clearStoredVideoAdjust();
  resetBookmarksStore();
});

describe("MoreMenuItems power-user actions", () => {
  test("exposes Bookmarks & A-B Loop, Picture Adjustments, Playback Info (Shift+I), and Keyboard Shortcuts (?)", async () => {
    const fired: string[] = [];
    const { container, rerender } = await render(
      <PlayerMenuButton
        label="More"
        tipSide="bottom"
        triggerClass="dk-pl-icon"
        activeDot={false}
        icon={<span>...</span>}
        open={true}
        onOpenChange={NOOP}
        sideOffset={8}
        popupProps={{ className: "scheme-dark dk-pl-menu" }}
      >
        <MoreMenuItems
          showPin={false}
          pinned={false}
          onTogglePin={NOOP}
          showSleep
          sleepLeft={null}
          onSleep={() => fired.push("sleep")}
          canShoot={false}
          shotSaved={false}
          onScreenshot={NOOP}
          onRevealScreenshot={NOOP}
          canHandOff={false}
          otherPlayers={[]}
          onHandOff={NOOP}
          watchLog={false}
          onCopyWatchLog={NOOP}
          showBookmarks
          bookmarksMeta="2"
          onBookmarks={() => fired.push("bookmarks")}
          showPicture
          pictureModified={true}
          onPicture={() => fired.push("picture")}
          showStats
          statsOpen={false}
          onToggleStats={() => fired.push("stats")}
          showShortcuts
          onShortcuts={() => fired.push("shortcuts")}
        />
      </PlayerMenuButton>,
    );

    const trigger = container.querySelector<HTMLButtonElement>('button[aria-label="More"]')!;
    expect(trigger.getAttribute("data-dot")).toBeNull();

    const menu = document.querySelector<HTMLElement>('[role="menu"]')!;
    expect(menu).not.toBeNull();
    expect(menu.textContent).toContain("Bookmarks & A-B Loop");
    expect(menu.textContent).toContain("Picture Adjustments");
    expect(menu.textContent).toContain("Adjusted");
    expect(menu.textContent).toContain("Playback Info");
    expect(menu.textContent).toContain("Shift+I");
    expect(menu.textContent).toContain("Keyboard Shortcuts");
    expect(menu.textContent).toContain("?");

    const findMenuItem = (text: string) =>
      [...menu.querySelectorAll<HTMLElement>('[role="menuitem"], [role="menuitemcheckbox"]')].find((el) => el.textContent?.includes(text))!;
    await click(findMenuItem("Bookmarks & A-B Loop"));
    await click(findMenuItem("Picture Adjustments"));
    await click(findMenuItem("Playback Info"));
    await click(findMenuItem("Keyboard Shortcuts"));
    expect(fired).toEqual(["bookmarks", "picture", "stats", "shortcuts"]);

    await rerender(
      <PlayerMenuButton
        label="More"
        tipSide="bottom"
        triggerClass="dk-pl-icon"
        activeDot={true}
        icon={<span>...</span>}
        open={false}
        onOpenChange={NOOP}
        sideOffset={8}
        popupProps={{ className: "scheme-dark dk-pl-menu" }}
      >
        <MoreMenuItems
          pinned={false}
          onTogglePin={NOOP}
          sleepLeft={null}
          onSleep={NOOP}
          canShoot={false}
          shotSaved={false}
          onScreenshot={NOOP}
          onRevealScreenshot={NOOP}
          canHandOff={false}
          otherPlayers={[]}
          onHandOff={NOOP}
          watchLog={false}
          onCopyWatchLog={NOOP}
          showStats
          statsOpen={true}
          onToggleStats={NOOP}
        />
      </PlayerMenuButton>,
    );
    expect(container.querySelector<HTMLButtonElement>('button[aria-label="More"]')!.getAttribute("data-dot")).toBe("true");
  });
});

describe("DeskPlayerChrome power-user wiring", () => {
  test("passes abLoop and bookmarks into Scrubber, renders active A-B loop pill, keeps Chapters conditional, and shows More active dot only when active", async () => {
    const media = new FakeMedia();
    media.duration = 600;
    const bookmarks: VideoBookmark[] = [{ id: "bm_1", time: 120, label: "Opening duel", createdAt: 1 }];
    const activeLoop: AbLoopState = { a: 252, b: 268 };
    const opened: DeskSheetKind[] = [];
    let cleared = 0;

    const { container, rerender } = await render(
      <DeskPlayerChrome
        {...baseChromeProps({
          media,
          abLoop: activeLoop,
          onClearAbLoop: () => cleared++,
          bookmarks,
          chaptersCount: 0,
          pictureModified: false,
          statsOpen: false,
          onToggleStats: NOOP,
          onOpenShortcuts: NOOP,
          onOpenSheet: (s) => opened.push(s),
        })}
      />,
    );

    // Scrubber receives both abLoop and bookmarks
    expect(container.querySelector(".scrubber-ab-range")).not.toBeNull();
    expect(container.querySelectorAll(".scrubber-ab-tick")).toHaveLength(2);
    expect(container.querySelectorAll(".scrubber-bookmark")).toHaveLength(1);

    // Active A-B loop pill appears near timeline with Clear action
    const loopPill = container.querySelector<HTMLElement>(".dk-pl-loop-pill");
    expect(loopPill).not.toBeNull();
    expect(loopPill!.getAttribute("data-active")).toBe("true");
    expect(loopPill!.textContent).toContain("Loop 4:12 - 4:28");
    expect(loopPill!.textContent).toContain("Clear");

    await click(container.querySelector(".dk-pl-loop-pill-main"));
    expect(opened).toEqual(["bookmarks"]);

    await click(container.querySelector(".dk-pl-loop-pill-clear"));
    expect(cleared).toBe(1);

    // Bottom bar omits Chapters when chaptersCount === 0
    const findAction = (label: string) =>
      [...container.querySelectorAll<HTMLButtonElement>(".dk-pl-action")].find((el) => el.textContent?.includes(label)) ?? null;
    expect(findAction("Chapters")).toBeNull();

    // More button has no active dot when neutral & stats closed
    expect(container.querySelector<HTMLButtonElement>('button[aria-label="More"]')!.getAttribute("data-dot")).toBeNull();

    // Rerender with chapters > 0, no loop, and pictureModified = true
    await rerender(
      <DeskPlayerChrome
        {...baseChromeProps({
          media,
          abLoop: { a: null, b: null },
          bookmarks: [],
          chaptersCount: 4,
          pictureModified: true,
          statsOpen: false,
          onToggleStats: NOOP,
          onOpenShortcuts: NOOP,
          onOpenSheet: (s) => opened.push(s),
        })}
      />,
    );

    expect(container.querySelector(".dk-pl-loop-pill")).toBeNull();
    expect(container.querySelector(".scrubber-ab-range")).toBeNull();
    expect(container.querySelector<HTMLButtonElement>('button[aria-label="More"]')!.getAttribute("data-dot")).toBe("true");

    const chaptersBtn = findAction("Chapters");
    expect(chaptersBtn).not.toBeNull();
    await click(chaptersBtn);
    expect(opened.at(-1)).toBe("chapters");
  });
});

describe("DeskPlayerSheets power-user sheets", () => {
  test("opens bookmarks, chapters, and picture sheets cleanly", async () => {
    const media = new FakeMedia();
    media.currentTime = 125;
    media.duration = 900;
    const chapters: MpvChapter[] = [
      { title: "Prologue", time: 0 },
      { title: "Arrival", time: 120 },
      { title: "Finale", time: 600 },
    ];
    const seeks: number[] = [];
    const adjusted: VideoAdjust[] = [];
    let setACalled = 0;

    const { container, rerender } = await render(
      <DeskPlayerSheets
        {...baseSheetsProps({
          media,
          options: "bookmarks",
          videoId: "tt999001",
          abLoop: { a: null, b: null },
          onSetAbA: () => setACalled++,
          onSeekTo: (t) => seeks.push(t),
        })}
      />,
    );

    expect(container.querySelector('.dk-pl-sheet[data-kind="bookmarks"]')).not.toBeNull();
    expect(container.querySelector(".bm-popover")).not.toBeNull();
    await click(byText(container, "button", "Set A"));
    expect(setACalled).toBe(1);
    await click(container.querySelector(".bm-add-btn"));
    expect(bookmarksForVideo("tt999001")).toHaveLength(1);

    await rerender(
      <DeskPlayerSheets
        {...baseSheetsProps({
          media,
          options: "chapters",
          chapters,
          onSeekChapter: (t) => {
            seeks.push(t);
            media.currentTime = t;
            media.dispatchEvent(new Event("seeking"));
          },
        })}
      />,
    );

    expect(container.querySelector('.dk-pl-sheet[data-kind="chapters"]')).not.toBeNull();
    // Matches Subtitles TrackRadioList rows rather than custom toolbar/progress cards.
    expect(container.querySelector(".va-chapters")).toBeNull();
    const chapterRows = [...container.querySelectorAll<HTMLButtonElement>('.dk-pl-track-row[role="radio"]')];
    expect(chapterRows).toHaveLength(3);
    const finaleBtn = chapterRows.find((el) => el.textContent?.includes("Finale"))!;
    expect(finaleBtn.getAttribute("aria-checked")).toBe("false");
    await click(finaleBtn);
    expect(seeks.at(-1)).toBe(600);
    // Selection updates immediately on "seeking" without waiting for a delayed "timeupdate".
    expect(finaleBtn.getAttribute("aria-checked")).toBe("true");
    // Even if a fast keyframe seek lands slightly before the chapter start, selection doesn't flicker back.
    await act(async () => {
      media.currentTime = 597.5;
      media.dispatchEvent(new Event("timeupdate"));
    });
    expect(finaleBtn.getAttribute("aria-checked")).toBe("true");

    await rerender(
      <DeskPlayerSheets
        {...baseSheetsProps({
          media,
          options: "picture",
          videoAdjust: DEFAULT_VIDEO_ADJUST,
          onVideoAdjustChange: (next) => adjusted.push(next),
          videoAdjustRemember: false,
          onVideoAdjustRememberChange: NOOP,
        })}
      />,
    );

    expect(container.querySelector('.dk-pl-sheet[data-kind="picture"]')).not.toBeNull();
    expect(container.querySelector(".va-panel")).not.toBeNull();
    await click(byText(container, "button", "Cinema"));
    expect(adjusted).toHaveLength(1);
    expect(adjusted[0]).toEqual({ brightness: -4, contrast: 8, saturation: -4, gamma: -4 });
  });
});

describe("Player end-to-end power wiring", () => {
  test("wires hotkeys (b, Shift+B, Shift+I, ?, ], h), HTML5 picture filter, and Play Queue Next handoff", async () => {
    const winSpies = [
      spyOn(appWindow, "onFocusChanged").mockImplementation(() => Promise.resolve(NOOP)),
      spyOn(appWindow, "onResized").mockImplementation(() => Promise.resolve(NOOP)),
      spyOn(appWindow, "isFullscreen").mockImplementation(() => Promise.resolve(false)),
      spyOn(appWindow, "setFullscreen").mockImplementation(() => Promise.resolve()),
      spyOn(appWindow, "canPin").mockImplementation(() => Promise.resolve(false)),
      spyOn(appWindow, "isMinimized").mockImplementation(() => Promise.resolve(false)),
    ];
    mockIPC(
      (cmd) => {
        if (cmd === "mpv_available") return false;
        if (cmd === "stream_probe") return "https://media.example.invalid/movie.mp4";
        if (cmd === "progress_for" || cmd === "downloads_list" || cmd === "external_players") return [];
        if (cmd === "meta") return { id: "tt555111", type: "movie", name: "Arrival", videos: [] };
        return null;
      },
      { shouldMockEvents: true },
    );

    const qc = makeQueryClient([
      [keys.mpv, false],
      [keys.meta("movie", "tt555111"), { id: "tt555111", type: "movie", name: "Arrival", videos: [] }],
      [keys.progress("tt555111"), []],
    ]);

    // Queue the currently playing title ahead of the next title to prove Player removes it on start and never replays it
    addToQueue({ metaId: "tt555111", type: "movie", name: "Arrival" }, { silent: true });
    addToQueue({ metaId: "tt555222", type: "movie", name: "Blade Runner 2049" }, { silent: true });

    let latestRoute: Route | null = null;
    function RouteSpy() {
      latestRoute = useRouter().current;
      return null;
    }

    try {
      const { container } = await renderWithQuery(
        <>
          <RouteSpy />
          <Player
            type="movie"
            metaId="tt555111"
            videoId="tt555111"
            stream={{ url: "https://media.example.invalid/movie.mp4" }}
          />
        </>,
        {
          qc,
          router: [{ name: "player", type: "movie", metaId: "tt555111", videoId: "tt555111" }],
          account: "signed-out",
        },
      );

      await waitFor(() => container.querySelector("video.player-video"));
      const video = container.querySelector<HTMLVideoElement>("video.player-video")!;
      expect(video).not.toBeNull();
      // Neutral picture adjustments apply zero CSS filter cost
      expect(video.style.filter).toBe("");

      Object.defineProperty(video, "duration", { value: 600, configurable: true });
      Object.defineProperty(video, "currentTime", { value: 60, writable: true, configurable: true });
      await act(async () => {
        video.dispatchEvent(new Event("loadedmetadata"));
        video.dispatchEvent(new Event("playing"));
      });
      await tick(0);
      // Playback start removed the currently playing item from the Play Queue so it won't replay
      expect(getPlayQueue().map((it) => it.metaId)).toEqual(["tt555222"]);

      // `b` sets point A, then sets point B and shows OSD pill + timeline loop pill
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "b", cancelable: true }));
      });
      expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Loop start set at 1:00");

      video.currentTime = 95;
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "b", cancelable: true }));
      });
      expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Looping 1:00 - 1:35");
      expect(container.querySelector(".dk-pl-loop-pill")?.textContent).toContain("Loop 1:00 - 1:35");

      // `Shift+B` drops instant bookmark and shows OSD pill
      video.currentTime = 252;
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "B", shiftKey: true, cancelable: true }));
      });
      expect(bookmarksForVideo("tt555111")).toHaveLength(1);
      expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Bookmarked");
      expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("4:12");

      // `Shift+I` toggles Playback Info StatsOverlay cleanly
      expect(container.querySelector(".stats-overlay")).toBeNull();
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "I", shiftKey: true, cancelable: true }));
      });
      expect(container.querySelector(".stats-overlay")).not.toBeNull();
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "I", shiftKey: true, cancelable: true }));
      });
      expect(container.querySelector(".stats-overlay")).toBeNull();

      // `]` steps speed & shows OSD pill; `h` nudges subtitle delay with Reset action
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "]", cancelable: true }));
      });
      expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("1.25x");

      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "h", cancelable: true }));
      });
      expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Subtitle delay");
      expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("+0.05s");
      expect(container.querySelector(".pl-osd-action")?.textContent).toContain("Reset");

      // `?` opens ShortcutsHud (hiding Command palette inside Player) and `?` closes it
      expect(container.querySelector(".shud-dialog")).toBeNull();
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "?", shiftKey: true, cancelable: true }));
      });
      const shortcutsDialog = container.querySelector(".shud-dialog");
      expect(shortcutsDialog).not.toBeNull();
      expect(shortcutsDialog?.textContent).not.toContain("Command palette");
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "?", shiftKey: true, cancelable: true }));
      });
      expect(container.querySelector(".shud-dialog")).toBeNull();

      // Open Picture Adjustments from More menu and select Cinema -> HTML5 <video> style.filter updates
      await click(container.querySelector('button[aria-label="More"]'));
      await waitFor(() => document.querySelector('[role="menu"]'));
      const moreMenu = document.querySelector<HTMLElement>('[role="menu"]')!;
      const picItem = [...moreMenu.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((el) =>
        el.textContent?.includes("Picture Adjustments"),
      )!;
      await click(picItem);
      await waitFor(() => container.querySelector(".dk-pl-sheet-close"));
      await click(byText(container, "button", "Cinema"));
      await tick(0);
      expect(video.style.filter).toContain("contrast(1.08)");
      // Close picture sheet so shortcuts / next episode proceed cleanly
      await click(container.querySelector(".dk-pl-sheet-close"));
      await tick(0);

      // Play Queue Next handoff via `Shift+N` consumes the queued item and replaces the route
      expect(getPlayQueue()).toHaveLength(1);
      await act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "N", shiftKey: true, cancelable: true }));
      });
      await tick(0);
      expect(getPlayQueue()).toHaveLength(0);
      expect(latestRoute).toMatchObject({ name: "player", type: "movie", metaId: "tt555222", videoId: "tt555222" });
    } finally {
      clearMocks();
      winSpies.forEach((s) => s.mockRestore());
    }
  });
});
