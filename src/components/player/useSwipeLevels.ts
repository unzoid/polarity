import { useRef, useState } from "react";

export type SwipeSide = "left" | "right";
export const SWIPE_START = 16;
export const SWIPE_EDGES = { side: 24, top: 40, bottom: 40 } as const;
export const SWIPE_SPAN = 0.6;

export function swipeSide(x: number, y: number, width: number, height: number): SwipeSide | null {
  if (width <= 0 || height <= 0) return null;
  if (x < SWIPE_EDGES.side || x > width - SWIPE_EDGES.side || y < SWIPE_EDGES.top || y > height - SWIPE_EDGES.bottom) return null;
  return x < width / 2 ? "left" : "right";
}

export function swipeAxis(dx: number, dy: number): "vertical" | "horizontal" | undefined {
  if (Math.hypot(dx, dy) < SWIPE_START) return undefined;
  return Math.abs(dy) > Math.abs(dx) * 1.2 ? "vertical" : "horizontal";
}

export function swipeLevel(start: number, dy: number, height: number, max = 1): number {
  if (height <= 0 || max <= 0) return start;
  return Math.round(Math.min(max, Math.max(0, start - (dy / (height * SWIPE_SPAN)) * max)) * 100) / 100;
}

export type SwipeLevels = {
  enabled: boolean;
  begin: (side: SwipeSide) => { level: number; max: number } | null;
  change: (side: SwipeSide, level: number) => void;
};

export function useSwipeLevels(options: SwipeLevels) {
  const live = useRef(options);
  live.current = options;
  const fingers = useRef(new Set<number>());
  const press = useRef<{ id: number; x: number; y: number; side: SwipeSide; height: number } | null>(null);
  const swipe = useRef<{ side: SwipeSide; y: number; level: number; max: number; height: number } | null>(null);
  const swiped = useRef(false);
  const [active, setActive] = useState<SwipeSide | null>(null);

  const stop = () => {
    press.current = null;
    if (!swipe.current) return;
    swipe.current = null;
    setActive(null);
  };
  const up = (e: React.PointerEvent) => {
    fingers.current.delete(e.pointerId);
    if (press.current?.id === e.pointerId) stop();
  };

  return {
    active,
    handlers: {
      onPointerDown: (e: React.PointerEvent) => {
        if (e.pointerType !== "touch") return;
        fingers.current.add(e.pointerId);
        if (fingers.current.size > 1) return stop();
        swiped.current = false;
        if (!live.current.enabled) return;
        const rect = e.currentTarget.getBoundingClientRect();
        const side = swipeSide(e.clientX - rect.left, e.clientY - rect.top, rect.width, rect.height);
        press.current = side ? { id: e.pointerId, x: e.clientX, y: e.clientY, side, height: rect.height } : null;
      },
      onPointerMove: (e: React.PointerEvent) => {
        const p = press.current;
        if (!p || p.id !== e.pointerId) return;
        const s = swipe.current;
        if (!s) {
          const axis = swipeAxis(e.clientX - p.x, e.clientY - p.y);
          if (!axis) return;
          const start = axis === "vertical" && live.current.enabled ? live.current.begin(p.side) : null;
          if (!start) return void (press.current = null);
          swipe.current = { side: p.side, y: e.clientY, level: start.level, max: start.max, height: p.height };
          swiped.current = true;
          setActive(p.side);
          return;
        }
        live.current.change(s.side, swipeLevel(s.level, e.clientY - s.y, s.height, s.max));
      },
      onPointerUp: up,
      onPointerCancel: up,
    },
    swallowClick: () => { const was = swiped.current; swiped.current = false; return was; },
  };
}
