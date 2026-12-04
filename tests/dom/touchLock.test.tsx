import { afterEach, expect, jest, test } from "bun:test";
import { act } from "react";
import { LOCK_CHIP_MS, TouchLockLayer, useTouchLock } from "../../src/components/player/TouchLock";
import { useSwipeLevels, type SwipeSide } from "../../src/components/player/useSwipeLevels";
import { byText, click, press, render } from "./render";

afterEach(() => jest.useRealTimers());

function Player({ available = true, onTap }: { available?: boolean; onTap: () => void }) {
  const lock = useTouchLock(available);
  return (
    <div className="player" onClick={onTap} onPointerDown={onTap}>
      <span data-locked={lock.locked} />
      {lock.available && <button type="button" onClick={(e) => (e.stopPropagation(), lock.lock())}>Lock screen</button>}
      {lock.locked && <TouchLockLayer onUnlock={lock.unlock} />}
    </div>
  );
}
const locked = (c: HTMLElement) => c.querySelector("[data-locked]")!.getAttribute("data-locked");

test("TouchLock blocks touches, auto-hides Unlock chip, intercepts Escape, and unlocks when unavailable", async () => {
  jest.useFakeTimers();
  let [taps, left] = [0, 0];
  const leave = (e: KeyboardEvent) => e.key === "Escape" && left++;
  window.addEventListener("keydown", leave);
  try {
    const { container, rerender } = await render(<Player onTap={() => taps++} />);
    await click(byText(container, "button", "Lock screen"));
    expect(locked(container)).toBe("true");
    const layer = container.querySelector<HTMLElement>(".player-lock")!;
    expect(container.textContent).not.toContain("Unlock");

    await act(async () => void layer.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })));
    await click(layer);
    expect(taps).toBe(0);
    expect(byText(container, "button", "Unlock")).toBeTruthy();

    await act(async () => void jest.advanceTimersByTime(LOCK_CHIP_MS + 10));
    expect(container.textContent).not.toContain("Unlock");

    await press("Escape", document.body);
    expect([left, locked(container)]).toEqual([0, "true"]);
    expect(byText(container, "button", "Unlock")).toBeTruthy();

    await click(byText(container, "button", "Unlock"));
    expect([locked(container), taps, container.querySelector(".player-lock")]).toEqual(["false", 0, null]);
    await press("Escape", document.body);
    expect(left).toBe(1);

    await click(byText(container, "button", "Lock screen"));
    expect(locked(container)).toBe("true");
    await rerender(<Player available={false} onTap={() => {}} />);
    expect(locked(container)).toBe("false");
    expect(container.textContent).not.toContain("Lock screen");
  } finally {
    window.removeEventListener("keydown", leave);
  }
});

test("useSwipeLevels: vertical touch swipe changes level and swallows click; sideways, edge, pinch, mouse, or disabled do nothing", async () => {
  const surface = { getBoundingClientRect: () => ({ left: 0, top: 0, width: 800, height: 400, right: 800, bottom: 400, x: 0, y: 0, toJSON: () => ({}) }) } as unknown as Element;
  const pointer = (id: number, x: number, y: number, type = "touch") =>
    ({ pointerId: id, clientX: x, clientY: y, pointerType: type, currentTarget: surface }) as unknown as React.PointerEvent;
  let swipe!: ReturnType<typeof useSwipeLevels>;
  const changes: [SwipeSide, number][] = [];
  function Surface({ enabled = true }: { enabled?: boolean }) {
    swipe = useSwipeLevels({ enabled, begin: () => ({ level: 0.5, max: 1 }), change: (side, level) => void changes.push([side, level]) });
    return <div data-active={swipe.active ?? ""} />;
  }

  const { container, rerender } = await render(<Surface />);
  await act(async () => swipe.handlers.onPointerDown(pointer(1, 600, 300)));
  await act(async () => swipe.handlers.onPointerMove(pointer(1, 600, 270)));
  expect(container.querySelector("div")!.getAttribute("data-active")).toBe("right");
  await act(async () => swipe.handlers.onPointerMove(pointer(1, 600, 210)));
  expect(changes).toEqual([["right", 0.75]]);
  await act(async () => swipe.handlers.onPointerUp(pointer(1, 600, 210)));
  expect(container.querySelector("div")!.getAttribute("data-active")).toBe("");
  expect([swipe.swallowClick(), swipe.swallowClick()]).toEqual([true, false]);

  changes.length = 0;
  const drag = async (from: [number, number], to: [number, number], type = "touch") => {
    await act(async () => swipe.handlers.onPointerDown(pointer(1, ...from, type)));
    await act(async () => swipe.handlers.onPointerMove(pointer(1, ...to, type)));
    await act(async () => swipe.handlers.onPointerMove(pointer(1, to[0], to[1] - 60, type)));
    await act(async () => swipe.handlers.onPointerUp(pointer(1, ...to, type)));
  };
  for (const args of [[[200, 200], [260, 200]], [[5, 200], [5, 150]], [[200, 395], [200, 300]], [[600, 300], [600, 250], "mouse"]] as const)
    await drag(args[0] as [number, number], args[1] as [number, number], args[2]);
  await act(async () => swipe.handlers.onPointerDown(pointer(1, 600, 300)));
  await act(async () => swipe.handlers.onPointerDown(pointer(2, 500, 300)));
  await act(async () => swipe.handlers.onPointerMove(pointer(1, 600, 200)));
  await act(async () => swipe.handlers.onPointerUp(pointer(2, 500, 300)));
  await act(async () => swipe.handlers.onPointerUp(pointer(1, 600, 200)));
  await rerender(<Surface enabled={false} />);
  await drag([600, 300], [600, 250]);
  expect([changes, swipe.swallowClick()]).toEqual([[], false]);
});
