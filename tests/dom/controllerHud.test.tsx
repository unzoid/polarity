import { afterEach, expect, jest, test } from "bun:test";
import { act } from "react";
import { ControllerHud } from "../../src/components/ControllerHud";
import { installGamepad } from "../../src/tv/gamepad";
import { render } from "./render";

// A controller the Gamepad API reports, plugged in or out by the tests.
let pads: Partial<Gamepad>[] = [];
Object.defineProperty(navigator, "getGamepads", { configurable: true, value: () => pads });
const pad = { id: "Example Pad (STANDARD GAMEPAD)", connected: true, buttons: [], axes: [] } as unknown as Gamepad;

const tick = (ms: number) => act(async () => void jest.advanceTimersByTime(ms));
async function plug(on: boolean) {
  pads = on ? [pad] : [];
  await act(async () => void window.dispatchEvent(new Event(on ? "gamepadconnected" : "gamepaddisconnected")));
  await tick(50);
}
// The pill is portalled to the page, outside the rendered container.
const pill = () => document.querySelector<HTMLElement>(".pad-hud");

afterEach(async () => {
  await plug(false);
  await tick(20_000);
  jest.useRealTimers();
});

test("a controller connecting shows the pill at the top with its name, then it leaves", async () => {
  jest.useFakeTimers();
  installGamepad();
  const { unmount } = await render(<ControllerHud />);
  await plug(true);
  expect(pill()?.querySelector("strong")?.textContent).toBe("Example Pad");
  expect(pill()?.closest('[role="status"]')).not.toBeNull();
  // No charge from the Gamepad API: no ring.
  expect(pill()?.querySelector(".pad-hud-battery")).toBeNull();
  expect(pill()?.hasAttribute("data-leaving")).toBe(false);
  await tick(10_000);
  expect(pill()?.hasAttribute("data-leaving")).toBe(true);
  await tick(600);
  expect(pill()).toBeNull();
  await unmount();
});

test("a controller going says so, crossed out", async () => {
  jest.useFakeTimers();
  installGamepad();
  const { unmount } = await render(<ControllerHud />);
  await plug(true);
  await plug(false);
  expect(pill()?.dataset.kind).toBe("disconnected");
  expect(pill()?.querySelector(".pad-hud-status")?.textContent).toBe("Disconnected");
  await unmount();
});
