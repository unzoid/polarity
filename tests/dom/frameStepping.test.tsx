import { afterAll, afterEach, beforeAll, expect, jest, spyOn, test } from "bun:test";
import { act, type ReactNode } from "react";
import { FrameLabel } from "../../src/components/player/PlayerClock";
import type { MediaLike } from "../../src/components/player/mpvMedia";
import { PAUSED_HIDE_MS, usePlayerChrome } from "../../src/components/player/usePlayerChrome";
import { STEP_SLOW_MS, useStepping } from "../../src/components/player/useStepping";
import { appWindow } from "../../src/lib/platform/window";
import { render } from "./render";

let focus: ReturnType<typeof spyOn>;
beforeAll(() => void (focus = spyOn(appWindow, "onFocusChanged").mockImplementation(() => Promise.resolve(() => {}))));
afterAll(() => focus.mockRestore());
afterEach(() => jest.useRealTimers());

const advance = (ms: number) => act(async () => void jest.advanceTimersByTime(ms));
let hooks: { poke: (instant?: boolean) => void; steps: ReturnType<typeof useStepping> };
function Screen({ paused, buffering = false }: { paused: boolean; buffering?: boolean }) {
  const steps = useStepping(paused, buffering);
  const c = usePlayerChrome(2000, paused && !steps.stepping);
  hooks = { poke: c.poke, steps };
  return <div data-chrome={c.chrome.visible} data-stepping={steps.stepping} data-spinner={steps.spinner} />;
}
const attr = (c: HTMLElement, name: string) => c.querySelector("div")!.getAttribute(name);

async function step(rerender: (n: ReactNode) => Promise<void>, ms = 40, buffering = true) {
  await act(async () => { hooks.poke(true); hooks.steps.begin(); });
  await rerender(<Screen paused buffering={buffering} />);
  await advance(ms);
  await rerender(<Screen paused />);
  await act(async () => hooks.steps.end());
}

test("#346: stepping hides controls on timer, outlives paused hide, clears on resume or leave", async () => {
  jest.useFakeTimers();
  const a = await render(<Screen paused={false} />);
  await step(a.rerender);
  expect([attr(a.container, "data-chrome"), attr(a.container, "data-stepping")]).toEqual(["true", "true"]);
  await advance(1000);
  await step(a.rerender);
  await advance(1900);
  expect(attr(a.container, "data-chrome")).toBe("true");
  await advance(200);
  expect(attr(a.container, "data-chrome")).toBe("false");
  await advance(PAUSED_HIDE_MS * 2);
  expect(attr(a.container, "data-stepping")).toBe("true");
  await act(async () => hooks.poke());
  expect([attr(a.container, "data-chrome"), attr(a.container, "data-stepping")]).toEqual(["true", "true"]);
  await a.rerender(<Screen paused={false} />);
  expect(attr(a.container, "data-stepping")).toBe("false");
  await a.unmount();

  const b = await render(<Screen paused />);
  await advance(1000);
  await step(b.rerender);
  await advance(2100);
  expect([attr(b.container, "data-chrome"), attr(b.container, "data-stepping")]).toEqual(["false", "true"]);
  await act(async () => hooks.steps.leave());
  expect(attr(b.container, "data-stepping")).toBe("false");
});

test("#346: rapid steps suppress spinner, slow step shows it after delay, non-step buffering shows at once; FrameLabel tracks time", async () => {
  jest.useFakeTimers();
  const { container, rerender } = await render(<Screen paused />);
  const spins: string[] = [];
  const watch = new MutationObserver(() => spins.push(attr(container, "data-spinner")!));
  watch.observe(container, { attributes: true, subtree: true });
  for (let i = 0; i < 20; i++) await step(rerender, 30);
  await advance(0);
  watch.disconnect();
  expect([spins.includes("true"), attr(container, "data-spinner")]).toEqual([false, "false"]);

  await act(async () => hooks.steps.begin());
  await rerender(<Screen paused buffering />);
  await advance(STEP_SLOW_MS - 50);
  expect(attr(container, "data-spinner")).toBe("false");
  await advance(100);
  expect(attr(container, "data-spinner")).toBe("true");
  await rerender(<Screen paused />);
  await act(async () => hooks.steps.end());
  await advance(1000);
  await rerender(<Screen paused buffering />);
  expect(attr(container, "data-spinner")).toBe("true");

  const media = Object.assign(new EventTarget(), { currentTime: 2, duration: 60, paused: true }) as unknown as MediaLike;
  const f = await render(<FrameLabel media={media} fps={24} />);
  expect(f.container.textContent).toBe("Frame 48");
  await act(async () => { (media as { currentTime: number }).currentTime = 2 + 1 / 24; media.dispatchEvent(new Event("timeupdate")); });
  expect(f.container.textContent).toBe("Frame 49");
});
