import { expect, test } from "bun:test";
import { followPredictive, onPredictiveBack, PREDICTIVE_BACK_EVENT, type BackDrag, type PredictiveBack } from "../../src/lib/platform/back";
import { pageDrag } from "../../src/lib/ui/pageDrag";

function activity() {
  const posted: string[] = [];
  const scope = Object.assign(new EventTarget(), { polarActions: { postMessage: (m: string) => void posted.push(m) } });
  const send = (phase: PredictiveBack["phase"], progress: number) => scope.dispatchEvent(new CustomEvent(PREDICTIVE_BACK_EVENT, { detail: { phase, progress } }));
  return { scope, posted, send };
}

test("Android's back gesture moves the page with the finger, and goes back once Android says so (#483)", () => {
  const a = activity();
  const [top, under] = [document.createElement("section"), document.createElement("section")];
  document.body.append(under, top);
  top.getBoundingClientRect = () => ({ width: 400 }) as DOMRect;
  const later: (() => void)[] = [];
  let [backs, handled] = [0, 0];
  const drag = pageDrag(() => ({ top, under }), () => backs++, (fn) => void later.push(fn));
  const off = onPredictiveBack(followPredictive(() => handled++, () => drag, () => 400), a.scope);
  expect(a.posted).toEqual(["predictive-back:on"]);

  a.send("begin", 0);
  expect(top.dataset.drag).toBe("top");
  a.send("move", 0.25);
  expect([top.style.transform, under.style.transform]).toEqual(["translate3d(100px, 0, 0)", "translate3d(-90px, 0, 0)"]);
  a.send("move", 0.5);
  expect(top.style.transform).toBe("translate3d(200px, 0, 0)");

  a.send("back", 1);
  expect(top.style.transform).toBe("translate3d(400px, 0, 0)");
  later.splice(0).forEach((fn) => fn());
  expect([backs, handled]).toEqual([1, 0]);

  off();
  expect(a.posted).toEqual(["predictive-back:on", "predictive-back:off"]);
  a.send("begin", 0);
  a.send("back", 1);
  expect([backs, handled]).toEqual([1, 0]);
});

test("early release cancels; declined/missing drag or button press falls through; activity notified once (#483)", () => {
  const seen: string[] = [];
  const drag: BackDrag = { begin: () => (seen.push("begin"), true), move: (x, w) => void seen.push(`move ${x}/${w}`), end: (b) => void seen.push(`end ${b}`) };
  let handled = 0;
  const follow = followPredictive(() => handled++, () => drag, () => 400);
  for (const [phase, progress] of [["begin", 0.1], ["move", 0.8], ["cancel", 0]] as const) follow({ phase, progress });
  expect(seen).toEqual(["begin", "move 40/400", "move 320/400", "end false"]);
  expect(handled).toBe(0);

  let taken = 0;
  const declines: BackDrag = { begin: () => false, move: () => void taken++, end: () => void taken++ };
  for (const getDrag of [() => undefined, () => declines]) {
    const before = handled;
    const f = followPredictive(() => handled++, getDrag, () => 400);
    for (const [phase, progress] of [["begin", 0], ["move", 0.6], ["cancel", 0]] as const) f({ phase, progress });
    expect(handled).toBe(before);
    f({ phase: "begin", progress: 0 });
    f({ phase: "back", progress: 1 });
    expect(handled).toBe(before + 1);
  }
  expect([handled, taken]).toEqual([2, 0]);

  followPredictive(() => handled++, () => declines)({ phase: "back", progress: 1 });
  expect(handled).toBe(3);

  const a = activity();
  const [one, two] = [onPredictiveBack(() => {}, a.scope), onPredictiveBack(() => {}, a.scope)];
  one();
  one();
  expect(a.posted).toEqual(["predictive-back:on"]);
  two();
  expect(a.posted).toEqual(["predictive-back:on", "predictive-back:off"]);

  const old = Object.assign(new EventTarget(), { polarDevice: {} });
  let heard = 0;
  const off = onPredictiveBack(() => heard++, old);
  old.dispatchEvent(new CustomEvent(PREDICTIVE_BACK_EVENT, { detail: { phase: "back", progress: 1 } }));
  expect(heard).toBe(0);
  off();
});
