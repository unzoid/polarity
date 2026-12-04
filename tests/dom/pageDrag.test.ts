import { expect, test } from "bun:test";
import { pageDrag } from "../../src/lib/ui/pageDrag";

function pages(height = 0) {
  const [top, under] = [document.createElement("section"), document.createElement("section")];
  document.body.append(under, top);
  top.getBoundingClientRect = () => ({ width: 400, height }) as DOMRect;
  return { top, under };
}
function clock() {
  const queue: (() => void)[] = [];
  return { later: (fn: () => void) => void queue.push(fn), run: () => queue.splice(0).forEach((fn) => fn()) };
}

test("top page tracks finger, clamps edges, settles back, and cancels on early release (#451)", () => {
  const p = pages();
  const t = clock();
  let backs = 0;
  const drag = pageDrag(() => p, () => backs++, t.later);
  expect(drag.begin()).toBe(true);
  expect([p.top.dataset.drag, p.under.dataset.drag]).toEqual(["top", "under"]);
  drag.move(100, 400);
  expect([p.top.style.transform, p.under.style.transform, p.under.style.getPropertyValue("--drag-in")]).toEqual([
    "translate3d(100px, 0, 0)", "translate3d(-90px, 0, 0)", "0.25",
  ]);
  drag.move(-20, 400);
  expect(p.top.style.transform).toBe("translate3d(0px, 0, 0)");

  drag.end(true);
  expect([p.top.style.transform, p.under.style.transform, p.top.dataset.dragSettle, drag.begin(), backs]).toEqual([
    "translate3d(400px, 0, 0)", "translate3d(0px, 0, 0)", "", false, 0,
  ]);
  t.run();
  expect(backs).toBe(1);
  t.run();
  expect([p.under.dataset.drag, p.under.style.transform, drag.begin()]).toEqual([undefined, "", true]);

  drag.move(150, 400);
  drag.end(false);
  expect(p.top.style.transform).toBe("translate3d(0px, 0, 0)");
  t.run();
  expect([backs, p.top.dataset.drag, p.top.style.transform]).toEqual([1, undefined, ""]);
  expect(pageDrag(() => null, () => backs++, t.later).begin()).toBe(false);
});

test("card-origin page shrinks uniformly, hides its slot in flight, and restores cleanly on release", () => {
  const [scrim, slot] = [document.createElement("div"), document.createElement("div")];
  document.body.append(scrim, slot);
  const p = { ...pages(800), scrim, card: { x: 20, y: 300, w: 120, h: 180, src: "https://media.example.com/poster.jpg", el: slot } };
  const t = clock();
  let backs = 0;
  const drag = pageDrag(() => p, () => backs++, t.later);
  expect(drag.begin()).toBe(true);
  expect([p.top.dataset.drag, p.top.style.transformOrigin, p.top.style.borderRadius, slot.style.visibility, scrim.dataset.dragActive]).toEqual([
    "card", "0 0", "38px", "hidden", "card",
  ]);
  drag.move(200, 400);
  expect([p.top.style.transform, p.top.style.borderRadius, p.under.style.transform, p.under.style.getPropertyValue("--drag-in")]).toEqual([
    "translate3d(108px, 40px, 0) scale(0.88)", "38px", "", "",
  ]);
  expect(Number(scrim.style.opacity)).toBeCloseTo(0.36, 2);

  drag.end(true, 0.9);
  expect(backs).toBe(0);
  t.run();
  expect([slot.style.visibility, backs]).toEqual(["", 1]);
  t.run();
  expect([p.top.dataset.drag, p.top.style.transform, scrim.style.opacity, scrim.dataset.dragActive]).toEqual([undefined, "", "", undefined]);
});
