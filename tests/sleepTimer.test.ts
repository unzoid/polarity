import { describe, expect, test } from "bun:test";
import { EXTEND_MS, extendSleep, FADE_MS, sleepDone, sleepGain, sleepLabel, sleepLeft, sleepWarns, startSleep, WARN_MS } from "../src/lib/playback/sleepTimer";

const T0 = 1_000_000, min = 60_000;

describe("sleepTimer (#270)", () => {
  test("minute timers: expiry, fade gain, last-minute warning, and +15 min extension", () => {
    expect(startSleep("off", T0)).toBeNull();
    const t30 = startSleep("30", T0)!;
    expect([sleepLeft(t30, T0), sleepLeft(t30, T0 + 29 * min), sleepDone(sleepLeft(t30, T0 + 30 * min - 1)), sleepDone(sleepLeft(t30, T0 + 30 * min)), sleepLeft(t30, T0, 10, 2)])
      .toEqual([30 * min, min, false, true, 30 * min]);

    const t15 = startSleep("15", T0)!, end = T0 + 15 * min;
    expect([sleepGain(sleepLeft(t15, end - FADE_MS - 1)), sleepGain(sleepLeft(t15, end)), sleepGain(null)]).toEqual([1, 0, 1]);
    expect(sleepGain(sleepLeft(t15, end - FADE_MS / 2))).toBeCloseTo(0.5);
    expect([sleepWarns(sleepLeft(t15, end - WARN_MS - 1)), sleepWarns(sleepLeft(t15, end - WARN_MS)), sleepWarns(sleepLeft(t15, end - 1)), sleepWarns(sleepLeft(t15, end))])
      .toEqual([false, true, true, false]);

    const at = end - 20_000, longer = extendSleep(t15, at, sleepLeft(t15, at));
    expect([sleepLeft(longer, at), sleepGain(sleepLeft(longer, at)), sleepWarns(sleepLeft(longer, at))]).toEqual([20_000 + EXTEND_MS, 1, false]);
  });

  test("episode-end timer and sleepLabel formatting", () => {
    const t = startSleep("episode", T0)!;
    expect([sleepLeft(t, T0, 120), sleepLeft(t, T0 + 5 * min, 120, 2), sleepDone(sleepLeft(t, T0, 0))]).toEqual([2 * min, min, true]);
    expect([sleepLeft(t, T0, NaN), sleepLeft(t, T0), sleepDone(null), sleepWarns(null), sleepGain(null)]).toEqual([null, null, false, false, 1]);
    expect(sleepWarns(sleepLeft(t, T0, 59))).toBe(true);
    expect(sleepGain(sleepLeft(t, T0, 15))).toBeCloseTo(0.5);
    const longer = extendSleep(t, T0, sleepLeft(t, T0, 45)!);
    expect([longer.kind, sleepLeft(longer, T0)]).toEqual(["at", 45_000 + EXTEND_MS]);
    expect([45_000, 12 * min + 30_000, 65 * min, 400, -5].map(sleepLabel)).toEqual(["0:45", "12:30", "1:05:00", "0:01", "0:00"]);
  });
});
