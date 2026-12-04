import { describe, expect, test } from "bun:test";
import "./storageStub";
import { actionFor, DEFAULT_BINDINGS } from "../src/lib/settings/keybinds";
import { createFrameStepper, FRAME_STEP_EVENT, fpsFromIntervals, frameAt, stepFrame, type StepDirection } from "../src/components/player/frameStep";
import type { MediaLike } from "../src/components/player/mpvMedia";
import { partyOfTwo } from "./partySim";

const key = (k: string, mods: Partial<KeyboardEvent> = {}) =>
  ({ key: k, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods }) as KeyboardEvent;

describe("frameStep (#243)", () => {
  test("keybinds, frameAt, fpsFromIntervals, and fallback seek", async () => {
    expect([DEFAULT_BINDINGS.frameBack, DEFAULT_BINDINGS.frameForward]).toEqual([[","], ["."]]);
    expect([actionFor(key(","), "player"), actionFor(key("."), "player"), actionFor(key(".", { repeat: true }), "player"), actionFor(key(","), "app"), actionFor(key(".", { ctrlKey: true }), "player")])
      .toEqual(["frameBack", "frameForward", "frameForward", null, null]);

    expect([frameAt(0, 24), frameAt(1, 24), frameAt(1001 / 24000 - 1e-9, 23.976), frameAt(2.5 / 25, 25)]).toEqual([0, 24, 1, 2]);
    const film = Array.from({ length: 16 }, (_, i) => (i % 5 === 4 ? 2 : 1) * (1001 / 24000) + (i % 2 ? 0.0004 : -0.0004));
    expect([fpsFromIntervals(film), fpsFromIntervals(Array(12).fill(0.04)), fpsFromIntervals(Array(12).fill(1 / 41)), fpsFromIntervals([0.04, 0.04])])
      .toEqual([23.976, 25, 41, null]);

    const media = new (class extends EventTarget {
      paused = false; duration = 60; private t = 10;
      get currentTime() { return this.t; }
      set currentTime(v: number) { this.t = v; queueMicrotask(() => this.dispatchEvent(new Event("seeked"))); }
      pause() { this.paused = true; }
    })() as unknown as MediaLike;
    let stepped = 0;
    media.addEventListener(FRAME_STEP_EVENT, () => stepped++);
    await stepFrame(media, 1, 25);
    expect(media.paused).toBe(true);
    expect(media.currentTime).toBeCloseTo(251.5 / 25, 6);
    await stepFrame(media, -1, 25);
    await stepFrame(media, -1, 25);
    expect([frameAt(media.currentTime, 25), stepped]).toEqual([249, 3]);
  });

  test("coalescing bounds pending steps, keeps latest direction, and survives failures", async () => {
    const ran: StepDirection[] = [], landings: (() => void)[] = [];
    const stepper = createFrameStepper((d) => (ran.push(d), new Promise<void>((r) => landings.push(r))));
    const land = async () => { landings.shift()?.(); for (let i = 0; i < 5; i++) await Promise.resolve(); };
    for (let i = 0; i < 30; i++) stepper.step(-1);
    expect([ran, stepper.busy]).toEqual([[-1], true]);
    await land();
    expect(ran).toEqual([-1, -1]);
    await land();
    expect([ran, stepper.busy]).toEqual([[-1, -1], false]);

    let calls = 0;
    const ran2: StepDirection[] = [];
    const s2 = createFrameStepper(async (d) => { ran2.push(d); if (calls++ === 0) throw new Error("mpv isn't running"); });
    s2.step(1); s2.step(-1); s2.step(1);
    for (let i = 0; i < 10; i++) await Promise.resolve();
    expect([ran2, s2.busy]).toEqual([[1, 1], false]);
  });

  test("in a watch party, frame stepping lands both members on the same frame", () => {
    const { sim, b, ma, mb } = partyOfTwo({}, { pauseFirst: true });
    sim.run(5000);
    expect(ma.paused && mb.paused).toBe(true);
    for (const direction of [1, 1, 1, -1] as const) {
      mb.currentTime = (frameAt(mb.currentTime, 24) + direction + 0.5) / 24;
      mb.dispatchEvent(new Event(FRAME_STEP_EVENT));
      sim.run(400);
    }
    sim.run(3000);
    expect(ma.paused && mb.paused && b.room.getParty()!.playback!.paused).toBe(true);
    expect(frameAt(ma.currentTime, 24)).toBe(frameAt(mb.currentTime, 24));
    expect(Math.abs(ma.currentTime - mb.currentTime)).toBeLessThan(0.005);
  });
});
