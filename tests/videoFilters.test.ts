import { beforeEach, describe, expect, test } from "bun:test";
import {
  activeChapterIndex,
  adjacentChapterTime,
  applyVideoAdjustToMpv,
  buildChapterList,
  clampVideoAdjust,
  clampVideoAdjustValue,
  clearStoredVideoAdjust,
  DEFAULT_VIDEO_ADJUST,
  isNeutralVideoAdjust,
  loadStoredVideoAdjust,
  matchVideoAdjustPreset,
  resetMpvVideoAdjustCache,
  saveStoredVideoAdjust,
  VIDEO_ADJUST_MAX,
  VIDEO_ADJUST_MIN,
  VIDEO_ADJUST_PRESET_MAP,
  VIDEO_ADJUST_STORAGE_KEY,
  videoCssFilter,
  type MpvPropertyTarget,
  type VideoAdjust,
} from "../src/lib/playback/videoFilters";

describe("videoFilters clamping & presets", () => {
  test("clamps single values into [-50, 50] and normalizes edge inputs", () => {
    expect(clampVideoAdjustValue(-120)).toBe(VIDEO_ADJUST_MIN);
    expect(clampVideoAdjustValue(999)).toBe(VIDEO_ADJUST_MAX);
    expect(clampVideoAdjustValue(-50)).toBe(-50);
    expect(clampVideoAdjustValue(50)).toBe(50);
    expect(clampVideoAdjustValue(12.6)).toBe(13);
    expect(clampVideoAdjustValue(-0)).toBe(0);
    expect(Object.is(clampVideoAdjustValue(-0.2), 0)).toBe(true);
    expect(clampVideoAdjustValue(Number.NaN)).toBe(0);
    expect(clampVideoAdjustValue(Number.POSITIVE_INFINITY)).toBe(0);
  });

  test("clampVideoAdjust normalizes partial and out-of-range objects", () => {
    expect(clampVideoAdjust(undefined)).toEqual(DEFAULT_VIDEO_ADJUST);
    expect(clampVideoAdjust({ brightness: 80, contrast: -80, saturation: 4.4 })).toEqual({
      brightness: 50,
      contrast: -50,
      saturation: 4,
      gamma: 0,
    });
  });

  test("isNeutralVideoAdjust detects neutral vs active tuning", () => {
    expect(isNeutralVideoAdjust(DEFAULT_VIDEO_ADJUST)).toBe(true);
    expect(isNeutralVideoAdjust(null)).toBe(true);
    expect(isNeutralVideoAdjust({ brightness: 0, contrast: 0, saturation: 0, gamma: 0 })).toBe(true);
    expect(isNeutralVideoAdjust({ brightness: 1, contrast: 0, saturation: 0, gamma: 0 })).toBe(false);
    expect(isNeutralVideoAdjust(VIDEO_ADJUST_PRESET_MAP.night)).toBe(false);
  });

  test("preset values and preset matching are exact", () => {
    expect(VIDEO_ADJUST_PRESET_MAP.neutral).toEqual({ brightness: 0, contrast: 0, saturation: 0, gamma: 0 });
    expect(VIDEO_ADJUST_PRESET_MAP.cinema).toEqual({ brightness: -4, contrast: 8, saturation: -4, gamma: -4 });
    expect(VIDEO_ADJUST_PRESET_MAP.vivid).toEqual({ brightness: 2, contrast: 10, saturation: 16, gamma: 0 });
    expect(VIDEO_ADJUST_PRESET_MAP.night).toEqual({ brightness: -14, contrast: -6, saturation: -8, gamma: -10 });

    expect(matchVideoAdjustPreset(VIDEO_ADJUST_PRESET_MAP.neutral)).toBe("neutral");
    expect(matchVideoAdjustPreset(VIDEO_ADJUST_PRESET_MAP.cinema)).toBe("cinema");
    expect(matchVideoAdjustPreset(VIDEO_ADJUST_PRESET_MAP.vivid)).toBe("vivid");
    expect(matchVideoAdjustPreset(VIDEO_ADJUST_PRESET_MAP.night)).toBe("night");
    expect(matchVideoAdjustPreset({ brightness: 5, contrast: 0, saturation: 0, gamma: 0 })).toBeNull();
  });
});

describe("videoCssFilter", () => {
  test("returns empty string when neutral for zero GPU filter cost", () => {
    expect(videoCssFilter(DEFAULT_VIDEO_ADJUST)).toBe("");
    expect(videoCssFilter(null)).toBe("");
    expect(videoCssFilter({ brightness: 0, contrast: 0, saturation: 0, gamma: 0 })).toBe("");
  });

  test("generates clean CSS filter strings for individual channels and presets", () => {
    expect(videoCssFilter({ brightness: 20, contrast: 0, saturation: 0, gamma: 0 })).toBe("brightness(1.2)");
    expect(videoCssFilter({ brightness: 0, contrast: -15, saturation: 0, gamma: 0 })).toBe("contrast(0.85)");
    expect(videoCssFilter({ brightness: 0, contrast: 0, saturation: 25, gamma: 0 })).toBe("saturate(1.25)");
    expect(videoCssFilter({ brightness: 0, contrast: 0, saturation: 0, gamma: -10 })).toBe("brightness(0.95)");

    expect(videoCssFilter(VIDEO_ADJUST_PRESET_MAP.vivid)).toBe("brightness(1.02) contrast(1.1) saturate(1.16)");
    expect(videoCssFilter(VIDEO_ADJUST_PRESET_MAP.cinema)).toBe("brightness(0.94) contrast(1.08) saturate(0.96)");
    expect(videoCssFilter(VIDEO_ADJUST_PRESET_MAP.night)).toBe("brightness(0.81) contrast(0.94) saturate(0.92)");
  });

  test("still emits a valid non-empty filter when brightness and gamma cancel out", () => {
    const out = videoCssFilter({ brightness: 10, contrast: 0, saturation: 0, gamma: -20 });
    expect(out.length).toBeGreaterThan(0);
    expect(out).toContain("brightness(");
  });
});

describe("applyVideoAdjustToMpv", () => {
  function mockMpv() {
    const calls: [string, unknown][] = [];
    const target: MpvPropertyTarget = {
      set(name, value) {
        calls.push([name, value]);
        return Promise.resolve();
      },
    };
    return { target, calls };
  }

  test("skips neutral initial call and null target", () => {
    const { target, calls } = mockMpv();
    expect(applyVideoAdjustToMpv(null, VIDEO_ADJUST_PRESET_MAP.cinema)).toBe(false);
    expect(applyVideoAdjustToMpv(target, DEFAULT_VIDEO_ADJUST)).toBe(false);
    expect(calls).toEqual([]);
  });

  test("only sets changed properties and resets back to 0 cleanly", () => {
    const { target, calls } = mockMpv();

    // First non-neutral apply sends only non-zero channels.
    expect(applyVideoAdjustToMpv(target, { brightness: 12, contrast: 0, saturation: -8, gamma: 0 })).toBe(true);
    expect(calls).toEqual([
      ["brightness", 12],
      ["saturation", -8],
    ]);
    calls.length = 0;

    // Re-applying identical values sends nothing.
    expect(applyVideoAdjustToMpv(target, { brightness: 12, contrast: 0, saturation: -8, gamma: 0 })).toBe(false);
    expect(calls).toEqual([]);

    // Tweaking one channel sends only that channel.
    expect(applyVideoAdjustToMpv(target, { brightness: 12, contrast: 6, saturation: -8, gamma: 0 })).toBe(true);
    expect(calls).toEqual([["contrast", 6]]);
    calls.length = 0;

    // Resetting to neutral sends 0 only for channels that were non-zero.
    expect(applyVideoAdjustToMpv(target, DEFAULT_VIDEO_ADJUST)).toBe(true);
    expect(calls).toEqual([
      ["brightness", 0],
      ["contrast", 0],
      ["saturation", 0],
    ]);
    calls.length = 0;

    // Subsequent neutral apply sends nothing.
    expect(applyVideoAdjustToMpv(target, DEFAULT_VIDEO_ADJUST)).toBe(false);
    expect(calls).toEqual([]);
  });

  test("clamps values and honors cache reset", () => {
    const { target, calls } = mockMpv();
    applyVideoAdjustToMpv(target, { brightness: 100, contrast: -90, saturation: 0, gamma: 0 });
    expect(calls).toEqual([
      ["brightness", 50],
      ["contrast", -50],
    ]);
    calls.length = 0;

    resetMpvVideoAdjustCache(target);
    applyVideoAdjustToMpv(target, { brightness: 50, contrast: -50, saturation: 0, gamma: 0 });
    expect(calls).toEqual([
      ["brightness", 50],
      ["contrast", -50],
    ]);
  });
});

describe("stored video adjustment persistence", () => {
  const store = new Map<string, string>();
  const mockStorage: Storage = {
    get length() { return store.size; },
    clear: () => store.clear(),
    getItem: (k) => store.get(k) ?? null,
    key: (i) => [...store.keys()][i] ?? null,
    removeItem: (k) => void store.delete(k),
    setItem: (k, v) => void store.set(k, v),
  };

  beforeEach(() => {
    store.clear();
    (globalThis as { localStorage?: Storage }).localStorage = mockStorage;
  });

  test("defaults to session-only neutral and persists only when remember=true", () => {
    expect(loadStoredVideoAdjust()).toEqual({ adjust: DEFAULT_VIDEO_ADJUST, remember: false });

    const vivid: VideoAdjust = { ...VIDEO_ADJUST_PRESET_MAP.vivid };
    saveStoredVideoAdjust(vivid, true);
    expect(loadStoredVideoAdjust()).toEqual({ adjust: vivid, remember: true });

    // Turning remember off removes stored data.
    saveStoredVideoAdjust(vivid, false);
    expect(store.has(VIDEO_ADJUST_STORAGE_KEY)).toBe(false);
    expect(loadStoredVideoAdjust()).toEqual({ adjust: DEFAULT_VIDEO_ADJUST, remember: false });
  });

  test("recovers cleanly from corrupt localStorage JSON and clearStoredVideoAdjust", () => {
    store.set(VIDEO_ADJUST_STORAGE_KEY, "{not-valid-json");
    expect(loadStoredVideoAdjust()).toEqual({ adjust: DEFAULT_VIDEO_ADJUST, remember: false });

    saveStoredVideoAdjust({ brightness: 8, contrast: 0, saturation: 0, gamma: 0 }, true);
    clearStoredVideoAdjust();
    expect(loadStoredVideoAdjust()).toEqual({ adjust: DEFAULT_VIDEO_ADJUST, remember: false });
  });
});

describe("chapter normalization, segment fallback, and navigation", () => {
  test("buildChapterList normalizes MpvChapter[], computes durations, and applies fallback titles", () => {
    const list = buildChapterList(
      [
        { title: "  Opening  ", time: 0 },
        { title: "", time: 120 },
        { time: 600 },
        { title: "Invalid", time: Number.NaN },
      ],
      1000,
    );

    expect(list).toHaveLength(3);
    expect(list[0]).toMatchObject({ index: 0, title: "Opening", time: 0, end: 120, duration: 120, source: "chapter" });
    expect(list[1]).toMatchObject({ index: 1, title: "Chapter 2", time: 120, end: 600, duration: 480, source: "chapter" });
    expect(list[2]).toMatchObject({ index: 2, title: "Chapter 3", time: 600, end: 1000, duration: 400, source: "chapter" });
  });

  test("buildChapterList sorts out-of-order chapters and prefers MKV chapters over segments", () => {
    const list = buildChapterList(
      [
        { title: "Act II", time: 300 },
        { title: "Act I", time: 0 },
      ],
      900,
      { intro: { start: 30, end: 120 } },
    );
    expect(list.map((c) => [c.title, c.time, c.duration, c.source])).toEqual([
      ["Act I", 0, 300, "chapter"],
      ["Act II", 300, 600, "chapter"],
    ]);
  });

  test("buildChapterList synthesizes navigable markers from SkipSegments when chapters are empty", () => {
    const list = buildChapterList([], 1400, {
      recap: { start: 0, end: 45 },
      intro: { start: 90, end: 180 },
      outro: { start: 1300, end: 1370 },
      postCredits: { start: 1370, end: 1400 },
    });

    expect(list.map((c) => ({ title: c.title, time: c.time, duration: c.duration, kind: c.segmentKind }))).toEqual([
      { title: "Recap", time: 0, duration: 45, kind: "recap" },
      { title: "Opening", time: 45, duration: 45, kind: undefined },
      { title: "Intro", time: 90, duration: 90, kind: "intro" },
      { title: "Main", time: 180, duration: 1120, kind: undefined },
      { title: "Credits", time: 1300, duration: 70, kind: "outro" },
      { title: "Post-Credits", time: 1370, duration: 30, kind: "postCredits" },
    ]);
    expect(list.every((c) => c.source === "segment")).toBe(true);
  });

  test("buildChapterList returns empty array when neither chapters nor valid segments exist", () => {
    expect(buildChapterList([], 1200)).toEqual([]);
    expect(buildChapterList([], 1200, { intro: null, recap: null, outro: null, postCredits: null })).toEqual([]);
  });

  test("activeChapterIndex locates the active chapter accurately", () => {
    const chapters = buildChapterList(
      [
        { title: "One", time: 10 },
        { title: "Two", time: 100 },
        { title: "Three", time: 250 },
      ],
      400,
    );

    expect(activeChapterIndex([], 50)).toBe(-1);
    expect(activeChapterIndex(chapters, 0)).toBe(-1);
    expect(activeChapterIndex(chapters, 9.9)).toBe(-1);
    expect(activeChapterIndex(chapters, 10)).toBe(0);
    expect(activeChapterIndex(chapters, 99.9)).toBe(0);
    expect(activeChapterIndex(chapters, 100)).toBe(1);
    expect(activeChapterIndex(chapters, 250)).toBe(2);
    expect(activeChapterIndex(chapters, 399)).toBe(2);
  });

  test("adjacentChapterTime enforces the 3-second restart rule for Previous and advances for Next", () => {
    const chapters = buildChapterList(
      [
        { title: "Ch 1", time: 0 },
        { title: "Ch 2", time: 60 },
        { title: "Ch 3", time: 180 },
      ],
      300,
    );

    // Next chapter navigation
    expect(adjacentChapterTime(chapters, 0, 1)).toBe(60);
    expect(adjacentChapterTime(chapters, 100, 1)).toBe(180);
    expect(adjacentChapterTime(chapters, 180, 1)).toBeNull();
    expect(adjacentChapterTime(chapters, 250, 1)).toBeNull();

    // Previous chapter — within 3 seconds of current chapter start -> jumps to PREVIOUS chapter
    expect(adjacentChapterTime(chapters, 60, -1)).toBe(0);
    expect(adjacentChapterTime(chapters, 62.5, -1)).toBe(0);
    expect(adjacentChapterTime(chapters, 63, -1)).toBe(0);
    expect(adjacentChapterTime(chapters, 182.9, -1)).toBe(60);

    // Previous chapter — more than 3 seconds into current chapter -> restarts CURRENT chapter
    expect(adjacentChapterTime(chapters, 63.1, -1)).toBe(60);
    expect(adjacentChapterTime(chapters, 120, -1)).toBe(60);
    expect(adjacentChapterTime(chapters, 200, -1)).toBe(180);

    // First chapter edge cases
    expect(adjacentChapterTime(chapters, 0, -1)).toBeNull();
    expect(adjacentChapterTime(chapters, 2.5, -1)).toBeNull();
    expect(adjacentChapterTime(chapters, 5, -1)).toBe(0);

    // Before first chapter when chapter 1 starts after 0
    const offsetChapters = buildChapterList([{ title: "Start", time: 20 }], 100);
    expect(adjacentChapterTime(offsetChapters, 5, 1)).toBe(20);
    expect(adjacentChapterTime(offsetChapters, 5, -1)).toBeNull();
  });
});
