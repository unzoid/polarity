import { expect, test } from "bun:test";
import { act } from "react";
import { OptionsOverlay, type OptionColumn } from "../../src/components/player/OptionsOverlay";
import { render } from "./render";

const columns: OptionColumn[] = [
  { title: "Audio", options: [{ id: "a", label: "English" }], value: "a", onSelect: () => {} },
  { title: "Subtitles", options: [{ id: "s", label: "Off" }], value: "s", onSelect: () => {} },
];
const RECTS = [{ left: 100, top: 100, right: 400, bottom: 300 }, { left: 500, top: 100, right: 800, bottom: 700 }];

async function open() {
  let closed = 0;
  const view = await render(<OptionsOverlay open media={null} columns={columns} onClose={() => closed++} />);
  view.container.querySelectorAll<HTMLElement>(".options-column").forEach((el, i) => {
    const r = RECTS[i];
    el.getBoundingClientRect = () => ({ ...r, x: r.left, y: r.top, width: r.right - r.left, height: r.bottom - r.top, toJSON: () => r }) as DOMRect;
  });
  const shade = view.container.querySelector<HTMLElement>(".options-shade")!;
  const tap = async (x: number, y: number, { to = [x, y], pointerType = "mouse", target = shade as Element } = {}) => {
    const init = { bubbles: true, button: 0, pointerId: 1, pointerType };
    await act(async () => void target.dispatchEvent(new PointerEvent("pointerdown", { ...init, clientX: x, clientY: y })));
    await act(async () => void target.dispatchEvent(new PointerEvent("pointerup", { ...init, clientX: to[0], clientY: to[1] })));
  };
  return { view, tap, closed: () => closed };
}

test("gaps, side/vertical/touch margins, drags, controls, and open dropdowns (#202, #320)", async () => {
  const p = await open();
  // Gaps, near-edge clicks, 50px sides, touch margins, drags, and ending inside do not close.
  for (const [x, y, opts] of [
    [450, 200, {}], [250, 600, {}], [85, 200, {}], [815, 715, {}], [50, 200, {}], [850, 600, {}], [60, 200, {}],
    [20, 200, { pointerType: "touch" }], [250, 65, { pointerType: "touch" }],
    [20, 400, { to: [20, 460] }], [20, 400, { to: [300, 200] }],
  ] as const)
    await p.tap(x, y, opts as Parameters<typeof p.tap>[2]);
  expect(p.closed()).toBe(0);

  // Clearly outside (corners, past side margin, 40px above/below, mouse at 20px) closes.
  let want = 0;
  for (const [x, y] of [[20, 20], [30, 200], [870, 200], [250, 60], [650, 740], [20, 200]] as const) {
    await p.tap(x, y);
    expect(p.closed()).toBe(++want);
  }

  // Control inside margin takes its own click without pointerdown closing first.
  const close = p.view.container.querySelector<HTMLElement>(".options-close")!;
  await p.tap(60, 200, { target: close });
  expect(p.closed()).toBe(want);
  await act(async () => close.click());
  expect(p.closed()).toBe(++want);

  // Open dropdown absorbs outside click.
  const popup = Object.assign(document.createElement("div"), { className: "select-popup" });
  document.body.append(popup);
  await p.tap(20, 20);
  expect(p.closed()).toBe(want);
  popup.remove();
  await p.tap(20, 20);
  expect(p.closed()).toBe(++want);
});
