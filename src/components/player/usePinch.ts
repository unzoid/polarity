import { useRef } from "react";

const THRESHOLD = 1.2;

export function pinchDirection(start: number, now: number): "out" | "in" | undefined {
  if (start <= 0) return undefined;
  return now / start >= THRESHOLD ? "out" : start / now >= THRESHOLD ? "in" : undefined;
}

export function usePinch(onPinch: (direction: "out" | "in") => void) {
  const points = useRef(new Map<number, { x: number; y: number }>());
  const start = useRef<number | undefined>(undefined);
  const done = useRef(false);
  const spread = () => {
    const [a, b] = [...points.current.values()];
    return a && b ? Math.hypot(a.x - b.x, a.y - b.y) : 0;
  };
  const end = (e: React.PointerEvent) => {
    points.current.delete(e.pointerId);
    if (points.current.size < 2) start.current = undefined;
    if (points.current.size === 0) done.current = false;
  };
  return {
    onPointerDown: (e: React.PointerEvent) => {
      if (e.pointerType !== "touch") return;
      points.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (points.current.size === 2) start.current = spread();
    },
    onPointerMove: (e: React.PointerEvent) => {
      if (!points.current.has(e.pointerId)) return;
      points.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (start.current === undefined || done.current) return;
      const direction = pinchDirection(start.current, spread());
      if (!direction) return;
      done.current = true;
      onPinch(direction);
    },
    onPointerUp: end,
    onPointerCancel: end,
  };
}
