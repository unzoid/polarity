import { describe, expect, test } from "bun:test";
import {
  MAX_PLAYBACK_SPEED,
  MAX_SUB_DELAY,
  MIN_PLAYBACK_SPEED,
  MIN_SUB_DELAY,
  clampSubDelay,
  formatPercentSeek,
  formatPlaybackSpeed,
  formatSubDelay,
  formatSubDelayLabel,
  parseQuickPlayerKey,
  percentSeekTarget,
  stepPlaybackSpeed,
  stepSubDelay,
  type QuickKeyEvent,
} from "../src/lib/playback/quickAdjust";

function keyEv(
  key: string,
  mods: Partial<Pick<QuickKeyEvent, "ctrlKey" | "altKey" | "metaKey" | "shiftKey" | "repeat" | "isComposing">> = {},
): QuickKeyEvent {
  return {
    key,
    ctrlKey: false,
    altKey: false,
    metaKey: false,
    shiftKey: false,
    ...mods,
  };
}

describe("stepPlaybackSpeed & formatPlaybackSpeed", () => {
  test("steps playback speed by ±0.25x and clamps to [0.25, 3]", () => {
    expect(MAX_PLAYBACK_SPEED).toBe(3);
    expect(stepPlaybackSpeed(1, 1)).toBe(1.25);
    expect(stepPlaybackSpeed(1, -1)).toBe(0.75);
    expect(stepPlaybackSpeed(0.25, -1)).toBe(MIN_PLAYBACK_SPEED);
    expect(stepPlaybackSpeed(0.3, -1)).toBe(MIN_PLAYBACK_SPEED);
    expect(stepPlaybackSpeed(3, 1)).toBe(MAX_PLAYBACK_SPEED);
    expect(stepPlaybackSpeed(2.9, 1)).toBe(MAX_PLAYBACK_SPEED);
  });

  test("handles non-finite or non-positive current speeds safely", () => {
    expect(stepPlaybackSpeed(Number.NaN, 1)).toBe(1.25);
    expect(stepPlaybackSpeed(0, -1)).toBe(0.75);
    expect(stepPlaybackSpeed(-2, 1)).toBe(1.25);
  });

  test("formats playback speed cleanly without trailing zeros", () => {
    expect(formatPlaybackSpeed(1)).toBe("1x");
    expect(formatPlaybackSpeed(1.25)).toBe("1.25x");
    expect(formatPlaybackSpeed(1.5)).toBe("1.5x");
    expect(formatPlaybackSpeed(2.0)).toBe("2x");
    expect(formatPlaybackSpeed(0.25)).toBe("0.25x");
  });
});

describe("clampSubDelay, stepSubDelay & formatSubDelay", () => {
  test("avoids IEEE-754 floating-point drift across repeated ±0.05s steps", () => {
    let delay = 0;
    for (let i = 0; i < 3; i++) delay = stepSubDelay(delay, 1);
    expect(delay).toBe(0.15);
    expect(String(delay)).toBe("0.15");
    expect(formatSubDelay(delay)).toBe("+0.15s");
    expect(formatSubDelayLabel(delay)).toBe("Subtitle delay +0.15s");

    for (let i = 0; i < 3; i++) delay = stepSubDelay(delay, -1);
    expect(delay).toBe(0);
    expect(Object.is(delay, -0)).toBe(false);
    expect(formatSubDelay(delay)).toBe("0.00s");
    expect(formatSubDelayLabel(delay)).toBe("Subtitle delay 0.00s");
  });

  test("clamps subtitle delay to [-30, +30] and sanitizes non-finite values", () => {
    expect(MIN_SUB_DELAY).toBe(-30);
    expect(MAX_SUB_DELAY).toBe(30);
    expect(clampSubDelay(15)).toBe(15);
    expect(clampSubDelay(-22.5)).toBe(-22.5);
    expect(clampSubDelay(32.5)).toBe(MAX_SUB_DELAY);
    expect(clampSubDelay(-35)).toBe(MIN_SUB_DELAY);
    expect(clampSubDelay(Number.NaN)).toBe(0);
    expect(clampSubDelay(Number.POSITIVE_INFINITY)).toBe(0);
    expect(clampSubDelay(-0)).toBe(0);
    expect(Object.is(clampSubDelay(-0), -0)).toBe(false);
    expect(stepSubDelay(30, 1)).toBe(30);
    expect(stepSubDelay(-30, -1)).toBe(-30);
  });

  test("formats positive, negative, zero, and near-zero values cleanly", () => {
    expect(formatSubDelay(0.05)).toBe("+0.05s");
    expect(formatSubDelay(0.1 + 0.05)).toBe("+0.15s");
    expect(formatSubDelay(-0.05)).toBe("-0.05s");
    expect(formatSubDelay(-1.5)).toBe("-1.50s");
    expect(formatSubDelay(0)).toBe("0.00s");
    expect(formatSubDelay(-0.001)).toBe("0.00s");
    expect(formatSubDelay(0.001)).toBe("0.00s");
  });
});

describe("percentSeekTarget & formatPercentSeek", () => {
  test("maps digits 0..9 to (digit * 10)% of duration", () => {
    expect(percentSeekTarget(0, 2900)).toBe(0);
    expect(percentSeekTarget(5, 2900)).toBe(1450);
    expect(percentSeekTarget(3, 100)).toBe(30);
    expect(percentSeekTarget(9, 1000)).toBe(900);
  });

  test("returns null for invalid digits or non-positive/non-finite durations", () => {
    expect(percentSeekTarget(-1, 1000)).toBeNull();
    expect(percentSeekTarget(10, 1000)).toBeNull();
    expect(percentSeekTarget(1.5, 1000)).toBeNull();
    expect(percentSeekTarget(5, 0)).toBeNull();
    expect(percentSeekTarget(5, -120)).toBeNull();
    expect(percentSeekTarget(5, Number.NaN)).toBeNull();
    expect(percentSeekTarget(5, Number.POSITIVE_INFINITY)).toBeNull();
  });

  test("formats percentage jump OSD label cleanly", () => {
    expect(formatPercentSeek(5, 1450)).toBe("50% · 24:10");
    expect(formatPercentSeek(0, 0)).toBe("0% · 0:00");
    expect(formatPercentSeek(9, 3661)).toBe("90% · 1:01:01");
  });
});

describe("parseQuickPlayerKey", () => {
  test("parses speed step and reset keys", () => {
    expect(parseQuickPlayerKey(keyEv("["))).toEqual({ type: "speedStep", delta: -1 });
    expect(parseQuickPlayerKey(keyEv("]"))).toEqual({ type: "speedStep", delta: 1 });
    expect(parseQuickPlayerKey(keyEv("Backspace"), { currentSpeed: 1.5, isTvMode: false })).toEqual({
      type: "speedReset",
    });
    expect(parseQuickPlayerKey(keyEv("Backspace"))).toEqual({ type: "speedReset" });
  });

  test("guards Backspace when in TV back mode or already at 1x", () => {
    expect(parseQuickPlayerKey(keyEv("Backspace"), { isTvMode: true, currentSpeed: 1.5 })).toBeNull();
    expect(parseQuickPlayerKey(keyEv("Backspace"), { isTvMode: false, currentSpeed: 1 })).toBeNull();
    expect(parseQuickPlayerKey(keyEv("Backspace"), { currentSpeed: 0.75 })).toEqual({ type: "speedReset" });
  });

  test("parses subtitle delay nudge keys g / h", () => {
    expect(parseQuickPlayerKey(keyEv("g"))).toEqual({ type: "subDelay", delta: -1 });
    expect(parseQuickPlayerKey(keyEv("h"))).toEqual({ type: "subDelay", delta: 1 });
    expect(parseQuickPlayerKey(keyEv("G", { shiftKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("H", { shiftKey: true }))).toBeNull();
  });

  test("parses digit keys 0..9 only without modifiers", () => {
    for (let d = 0; d <= 9; d++) {
      expect(parseQuickPlayerKey(keyEv(String(d)))).toEqual({ type: "percentSeek", digit: d });
    }
    expect(parseQuickPlayerKey(keyEv("5", { shiftKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("5", { ctrlKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("5", { altKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("5", { metaKey: true }))).toBeNull();
  });

  test("parses ?, Shift+N, Shift+P, PageUp, PageDown", () => {
    expect(parseQuickPlayerKey(keyEv("?", { shiftKey: true }))).toEqual({ type: "toggleShortcuts" });
    expect(parseQuickPlayerKey(keyEv("?"))).toEqual({ type: "toggleShortcuts" });
    expect(parseQuickPlayerKey(keyEv("N", { shiftKey: true }))).toEqual({ type: "nextEpisode" });
    expect(parseQuickPlayerKey(keyEv("n", { shiftKey: true }))).toEqual({ type: "nextEpisode" });
    expect(parseQuickPlayerKey(keyEv("P", { shiftKey: true }))).toEqual({ type: "prevEpisode" });
    expect(parseQuickPlayerKey(keyEv("p", { shiftKey: true }))).toEqual({ type: "prevEpisode" });
    expect(parseQuickPlayerKey(keyEv("n"))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("p"))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("PageUp"))).toEqual({ type: "prevChapter" });
    expect(parseQuickPlayerKey(keyEv("PageDown"))).toEqual({ type: "nextChapter" });
  });

  test("allows AltGr (Ctrl+Alt without Meta) for [ and ] on European layouts", () => {
    expect(parseQuickPlayerKey(keyEv("[", { ctrlKey: true, altKey: true }))).toEqual({ type: "speedStep", delta: -1 });
    expect(parseQuickPlayerKey(keyEv("]", { ctrlKey: true, altKey: true }))).toEqual({ type: "speedStep", delta: 1 });
    expect(parseQuickPlayerKey(keyEv("[", { ctrlKey: true, altKey: true, metaKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("g", { ctrlKey: true, altKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("5", { ctrlKey: true, altKey: true }))).toBeNull();
  });

  test("ignores Ctrl, Alt, Meta modifiers and IME composition", () => {
    expect(parseQuickPlayerKey(keyEv("[", { ctrlKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("]", { metaKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("g", { altKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("?", { ctrlKey: true, shiftKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("N", { ctrlKey: true, shiftKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("PageUp", { altKey: true }))).toBeNull();
    expect(parseQuickPlayerKey(keyEv("h", { isComposing: true }))).toBeNull();
  });
});
