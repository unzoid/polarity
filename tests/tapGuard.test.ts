import { expect, test } from "bun:test";
import { SLOP_PX } from "../src/lib/platform/longPress";
import { CLICK_MS, GLIDE_MS, guardTaps, MOVING_MS } from "../src/lib/platform/tapGuard";

function setup() {
  const page = new EventTarget();
  let now = 1000;
  const off = guardTaps(page as unknown as Window, () => now);
  const tick = (ms: number) => void (now += ms);
  const send = (type: string, target?: unknown, extra: object = {}) => {
    const e = Object.assign(new Event(type, { cancelable: true }), extra);
    if (target !== undefined) Object.defineProperty(e, "target", { value: target });
    page.dispatchEvent(e);
    return !e.defaultPrevented;
  };
  const touch = (type: string, points: { x: number; y: number }[] = [], target?: unknown) =>
    send(type, target, { touches: points.map((p) => ({ clientX: p.x, clientY: p.y })) });
  const scroll = (target?: unknown) => send("scroll", target);
  const click = (detail = 1, target?: unknown) => send("click", target, { detail });
  const tap = (x = 40, y = 50, target?: unknown) => { touch("touchstart", [{ x, y }], target); tick(80); touch("touchend", [], target); tick(10); };
  const swipe = (y0: number, y1: number, scrolled = false, target?: unknown) => {
    touch("touchstart", [{ x: 40, y: y0 }], target);
    touch("touchmove", [{ x: 40, y: y1 }], target);
    if (scrolled) scroll(target);
    touch("touchend", [], target);
  };
  return { tick, touch, scroll, click, tap, swipe, off };
}

test("allows taps within slop, blocks scrolls/flings/glides/multi-touch, and permits keys & late clicks", () => {
  const p = setup();
  p.tap();
  expect(p.click()).toBe(true);
  p.touch("touchstart", [{ x: 40, y: 50 }]);
  p.touch("touchmove", [{ x: 40 + SLOP_PX - 1, y: 50 }]);
  p.touch("touchend");
  expect(p.click()).toBe(true);

  p.swipe(300, 300 - SLOP_PX - 1, true);
  p.tick(20);
  expect(p.click()).toBe(false);
  p.tick(MOVING_MS + 1);
  p.tap();
  expect(p.click()).toBe(true);

  p.swipe(400, 100, true);
  for (let i = 0; i < 20; i++) { p.tick(16); p.scroll(); }
  p.tick(16);
  p.tap();
  expect(p.click()).toBe(false);
  p.tick(MOVING_MS + 1);
  p.tap();
  expect(p.click()).toBe(true);

  p.swipe(300, 200);
  expect(p.click(0)).toBe(true);
  p.tick(CLICK_MS + 1);
  expect(p.click()).toBe(true);

  p.touch("touchstart", [{ x: 40, y: 50 }, { x: 90, y: 50 }]);
  p.touch("touchend");
  expect(p.click()).toBe(false);
});

test("ignores autonomous scroll, unsubscribes on off(), and permits taps outside gliding list", () => {
  const auto = setup();
  auto.scroll(); auto.tick(10); auto.tap();
  expect(auto.click()).toBe(true);
  auto.swipe(400, 100);
  auto.tick(GLIDE_MS + 1);
  auto.scroll(); auto.tick(10); auto.tap();
  expect(auto.click()).toBe(true);

  auto.off();
  auto.swipe(300, 100);
  expect(auto.click()).toBe(true);

  const nav = setup();
  const row = {}, navbar = {}, list = { contains: (n: unknown) => n === row };
  nav.touch("touchstart", [{ x: 40, y: 400 }], row);
  nav.touch("touchmove", [{ x: 40, y: 100 }], row);
  nav.scroll(list);
  nav.touch("touchend", [], row);
  nav.tick(50);
  nav.scroll(list);
  nav.tap(300, 20, navbar);
  expect(nav.click(1, navbar)).toBe(true);
  nav.scroll(list);
  nav.tap(40, 400, row);
  expect(nav.click(1, row)).toBe(false);
});
