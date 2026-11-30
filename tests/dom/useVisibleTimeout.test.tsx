import { afterEach, expect, jest, test } from "bun:test";
import { act } from "react";
import { useVisibleTimeout } from "../../src/lib/ui/useVisibleTimeout";
import { render } from "./render";

const tick = (ms: number) => act(async () => void jest.advanceTimersByTime(ms));

function setHidden(hidden: boolean) {
  Object.defineProperty(document, "hidden", { value: hidden, configurable: true });
  document.dispatchEvent(new Event("visibilitychange"));
}

afterEach(() => {
  setHidden(false);
  jest.useRealTimers();
});

function Probe({ active, ms, paused, resetKey, onExpire }: { active: boolean; ms: number; paused?: boolean; resetKey?: number; onExpire: () => void }) {
  useVisibleTimeout(active, ms, onExpire, { paused, resetKey });
  return null;
}

test("pauses timer while tab is hidden and resumes with remaining time", async () => {
  jest.useFakeTimers();
  let expired = 0;
  const { unmount } = await render(<Probe active ms={5000} onExpire={() => expired++} />);

  await tick(2000);
  expect(expired).toBe(0);

  await act(async () => setHidden(true));
  await tick(10000);
  expect(expired).toBe(0);

  await act(async () => setHidden(false));
  await tick(2900);
  expect(expired).toBe(0);

  await tick(200);
  expect(expired).toBe(1);
  await unmount();
});

test("restarts full duration when resetKey changes", async () => {
  jest.useFakeTimers();
  let expired = 0;
  const onExpire = () => expired++;
  const view = await render(<Probe active ms={4000} resetKey={1} onExpire={onExpire} />);

  await tick(3000);
  expect(expired).toBe(0);

  await view.rerender(<Probe active ms={4000} resetKey={2} onExpire={onExpire} />);
  await tick(2000);
  expect(expired).toBe(0);

  await tick(2100);
  expect(expired).toBe(1);
  await view.unmount();
});
