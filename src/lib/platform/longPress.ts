import { os } from "./device";

export const longPressMenus = os === "ios";
export const HOLD_MS = 500;
export const SLOP_PX = 10;
export type Held = { target: EventTarget | null; x: number; y: number };

type Clock = { set: (fn: () => void, ms: number) => unknown; clear: (id: unknown) => void };
const realClock: Clock = { set: (fn, ms) => setTimeout(fn, ms), clear: (id) => clearTimeout(id as number) };

export function onLongPress(
  handler: (held: Held) => boolean,
  target: Pick<Window, "addEventListener" | "removeEventListener"> = window,
  clock: Clock = realClock,
): () => void {
  let from: Held | null = null;
  let timer: unknown;
  let swallow = false;
  const stop = () => {
    if (timer !== undefined) clock.clear(timer);
    timer = undefined;
    from = null;
  };
  const start = (e: TouchEvent) => {
    stop();
    swallow = false;
    const t = e.touches[0];
    if (!t || e.touches.length > 1) return;
    from = { target: e.target, x: t.clientX, y: t.clientY };
    timer = clock.set(() => {
      timer = undefined;
      const held = from;
      from = null;
      if (held) swallow = handler(held);
    }, HOLD_MS);
  };
  const move = (e: TouchEvent) => {
    const t = e.touches[0];
    if (from && t && (e.touches.length > 1 || Math.hypot(t.clientX - from.x, t.clientY - from.y) > SLOP_PX)) stop();
  };
  const click = (e: Event) => {
    if (!swallow) return;
    swallow = false;
    e.preventDefault();
    e.stopPropagation();
  };
  const passive = { passive: true, capture: true };
  const listeners = [["touchstart", start, passive], ["touchmove", move, passive], ["touchend", stop, passive], ["touchcancel", stop, passive], ["click", click, { capture: true }]] as const;
  for (const [type, fn, opts] of listeners) target.addEventListener(type, fn as EventListener, opts);
  return () => { stop(); for (const [type, fn, opts] of listeners) target.removeEventListener(type, fn as EventListener, opts); };
}

export function openContextMenu({ target, x, y }: Held, scope: Pick<Window, "addEventListener" | "removeEventListener"> = window): boolean {
  if (!(target instanceof Element)) return false;
  let reached = false;
  const seen = () => (reached = true);
  scope.addEventListener("contextmenu", seen);
  const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: x, clientY: y });
  target.dispatchEvent(e);
  scope.removeEventListener("contextmenu", seen);
  return e.defaultPrevented && !reached;
}
