import type { Transition } from "motion/react";

export const ease = { out: [0.23, 1, 0.32, 1], inOut: [0.77, 0, 0.175, 1], drawer: [0.32, 0.72, 0, 1] } as const;
export const cssEase = (curve: readonly number[]) => `cubic-bezier(${curve.join(", ")})`;

export const springs = {
  ui: { type: "spring", bounce: 0, duration: 0.28 },
  sheet: { type: "spring", bounce: 0, duration: 0.3 },
  bottomSheet: { type: "spring", bounce: 0, duration: 0.35 },
  profileSheet: { type: "spring", stiffness: 400, damping: 40, mass: 1 },
  settle: { type: "spring", bounce: 0.15, duration: 0.3 },
  tabs: { type: "spring", bounce: 0, duration: 0.26 },
} satisfies Record<string, Transition>;

export const project = (velocity: number, decelerationRate = 0.998) => ((velocity / 1000) * decelerationRate) / (1 - decelerationRate);
export const rubberband = (overshoot: number, dimension: number, constant = 0.55) => (overshoot * dimension * constant) / (dimension + constant * Math.abs(overshoot));

const COMPOSITED = new Set(["offset", "transform", "opacity", "filter"]);

export function splitComposited(frames: Keyframe[]): Keyframe[][] {
  const pick = (keep: (k: string) => boolean) => frames.map((f) => Object.fromEntries(Object.entries(f).filter(([k]) => keep(k))) as Keyframe);
  const rest = pick((k) => k === "offset" || !COMPOSITED.has(k));
  return rest.some((f) => Object.keys(f).length > 1) ? [pick((k) => COMPOSITED.has(k)), rest] : [frames];
}
