import { afterEach, describe, expect, jest, test } from "bun:test";
import { KEEP_AWAKE_RELEASE_GRACE_MS, keepScreenOn, leaveApp, resetKeepScreenOn, setImmersive, setPlayerCursorHidden } from "../src/lib/platform/back";

afterEach(() => {
  jest.useRealTimers();
  resetKeepScreenOn();
});

describe("leaving the app at the root (Android Back)", () => {
  test("the activity goes to the background through the bridge; the process isn't ended", async () => {
    let left = 0;
    let quit = 0;
    await leaveApp({ polarDevice: { leave: () => void left++ } }, async () => void quit++);
    expect(left).toBe(1);
    expect(quit).toBe(0);
  });

  test("without the bridge (an older app shell), the app quits as before", async () => {
    let quit = 0;
    await leaveApp({}, async () => void quit++);
    await leaveApp({ polarDevice: {} }, async () => void quit++);
    expect(quit).toBe(2);
  });
});

test("the player asks Android for immersive mode and gives the bars back (#178)", () => {
  const calls: boolean[] = [];
  setImmersive(true, { polarDevice: { immersive: (on) => calls.push(on) } });
  setImmersive(false, { polarDevice: { immersive: (on) => calls.push(on) } });
  expect(calls).toEqual([true, false]);
  // No bridge (desktop, iOS) or an older shell without the call: nothing happens.
  expect(() => setImmersive(true, {})).not.toThrow();
  expect(() => setImmersive(true, { polarDevice: {} })).not.toThrow();
});

test("a playing video keeps an Android screen on, and lets it go after", () => {
  const posted: string[] = [];
  keepScreenOn(true, { polarActions: { postMessage: (m: string) => void posted.push(m) } });
  keepScreenOn(false, { polarActions: { postMessage: (m: string) => void posted.push(m) } });
  expect(posted).toEqual(["awake:on", "awake:off"]);
  const calls: boolean[] = [];
  keepScreenOn(true, { polarDevice: { keepAwake: (on) => calls.push(on) } });
  expect(calls).toEqual([true]);
  // No bridge, or an older shell without the call: nothing happens.
  expect(() => keepScreenOn(true, {})).not.toThrow();
  expect(() => keepScreenOn(true, { polarDevice: {} })).not.toThrow();
});

test("a Mac hides the pointer over the playing video natively, and shows it again", async () => {
  const sent: [string, { hidden: boolean }][] = [];
  const send = async (command: string, args: { hidden: boolean }) => void sent.push([command, args]);
  setPlayerCursorHidden(true, send);
  setPlayerCursorHidden(false, send);
  expect(sent).toEqual([["player_set_cursor_hidden", { hidden: true }], ["player_set_cursor_hidden", { hidden: false }]]);
  // A shell that refuses the call, or no Mac shell at all (this test's): nothing throws.
  expect(() => setPlayerCursorHidden(true, () => Promise.reject(new Error("no window")))).not.toThrow();
  expect(() => setPlayerCursorHidden(true)).not.toThrow();
  await Promise.resolve();
});

describe("window changes go to the app's own message channel when the shell has one", () => {
  test("leave and immersive are posted as messages, not called on the interface every frame can see", async () => {
    const posted: string[] = [];
    const interfaceCalls: string[] = [];
    const scope = {
      polarActions: { postMessage: (m: string) => void posted.push(m) },
      polarDevice: { leave: () => void interfaceCalls.push("leave"), immersive: () => void interfaceCalls.push("immersive") },
    };
    let quit = 0;
    await leaveApp(scope, async () => void quit++);
    setImmersive(true, scope);
    setImmersive(false, scope);
    expect(posted).toEqual(["leave", "immersive:on", "immersive:off"]);
    expect(interfaceCalls).toEqual([]);
    expect(quit).toBe(0);
  });
});

describe("desktop/macOS keepScreenOn refcounting and release grace", () => {
  test("sends player_keep_awake via native bridge, refcounts overlapping callers, and cancels release across remount grace", async () => {
    jest.useFakeTimers();
    const sent: [string, { on: boolean }][] = [];
    const send = async (command: string, args: { on: boolean }) => void sent.push([command, args]);

    // First acquire sends on:true immediately; nested acquire increments refcount without duplicate IPC.
    keepScreenOn(true, {}, send);
    keepScreenOn(true, {}, send);
    expect(sent).toEqual([["player_keep_awake", { on: true }]]);

    // Dropping one of two refs does not release even after grace expires.
    keepScreenOn(false, {}, send);
    jest.advanceTimersByTime(KEEP_AWAKE_RELEASE_GRACE_MS + 50);
    expect(sent).toEqual([["player_keep_awake", { on: true }]]);

    // Episode-switch remount: release last ref then re-acquire within grace -> never drops assertion!
    keepScreenOn(false, {}, send);
    jest.advanceTimersByTime(Math.floor(KEEP_AWAKE_RELEASE_GRACE_MS / 2));
    keepScreenOn(true, {}, send);
    jest.advanceTimersByTime(KEEP_AWAKE_RELEASE_GRACE_MS + 50);
    expect(sent).toEqual([["player_keep_awake", { on: true }]]);

    // Final release emits on:false only after KEEP_AWAKE_RELEASE_GRACE_MS.
    keepScreenOn(false, {}, send);
    jest.advanceTimersByTime(KEEP_AWAKE_RELEASE_GRACE_MS - 10);
    expect(sent).toEqual([["player_keep_awake", { on: true }]]);
    jest.advanceTimersByTime(20);
    expect(sent).toEqual([["player_keep_awake", { on: true }], ["player_keep_awake", { on: false }]]);
  });

  test("logs rejected player_keep_awake IPC without throwing", async () => {
    const failing = () => Promise.reject(new Error("power assertion failed"));
    expect(() => keepScreenOn(true, {}, failing)).not.toThrow();
    await Promise.resolve();
  });
});
