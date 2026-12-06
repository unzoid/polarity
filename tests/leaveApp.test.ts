import { describe, expect, test } from "bun:test";
import { keepScreenOn, leaveApp, setImmersive, setPlayerCursorHidden } from "../src/lib/platform/back";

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
