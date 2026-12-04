import { SLOP_PX } from "./longPress";

export const MOVING_MS = 100;
export const GLIDE_MS = 3000;
export const CLICK_MS = 600;

const inside = (list: EventTarget | null, node: EventTarget | null) =>
  !list || !node || typeof (list as Node).contains !== "function" || (list as Node).contains(node as Node);

export function guardTaps(
  target: Pick<Window, "addEventListener" | "removeEventListener"> = window,
  now: () => number = () => performance.now(),
): () => void {
  let from: { x: number; y: number } | null = null;
  let deliberate = true, moved = false, touching = false;
  let flungAt = -Infinity, scrolledAt = -Infinity, swallowUntil = -Infinity;
  let scroller: EventTarget | null = null;

  const start = (e: TouchEvent) => {
    const t = e.touches[0];
    touching = true;
    moved = false;
    from = null;
    swallowUntil = -Infinity;
    if (!t || e.touches.length > 1) return void (deliberate = false);
    from = { x: t.clientX, y: t.clientY };
    deliberate = now() - scrolledAt > MOVING_MS || !inside(scroller, e.target);
  };
  const move = (e: TouchEvent) => {
    const t = e.touches[0];
    if (from && t && !moved && (e.touches.length > 1 || Math.hypot(t.clientX - from.x, t.clientY - from.y) > SLOP_PX)) {
      moved = true;
      deliberate = false;
    }
  };
  const end = () => {
    touching = false;
    from = null;
    if (moved) flungAt = now();
    if (!deliberate) swallowUntil = now() + CLICK_MS;
  };
  const scroll = (e: Event) => { if (touching || now() - flungAt < GLIDE_MS) { scrolledAt = now(); scroller = e.target; } };
  const click = (e: Event) => {
    if (now() > swallowUntil || (e as MouseEvent).detail === 0) return;
    swallowUntil = -Infinity;
    e.preventDefault();
    e.stopPropagation();
  };

  const passive = { passive: true, capture: true };
  const listeners = [["touchstart", start, passive], ["touchmove", move, passive], ["touchend", end, passive], ["touchcancel", end, passive], ["scroll", scroll, passive], ["click", click, { capture: true }]] as const;
  for (const [type, fn, opts] of listeners) target.addEventListener(type, fn as EventListener, opts);
  return () => { for (const [type, fn, opts] of listeners) target.removeEventListener(type, fn as EventListener, opts); };
}
