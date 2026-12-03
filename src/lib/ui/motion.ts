import type { Transition } from "motion/react";

/** The CSS easing tokens (tokens.css), for Motion's tweens. */
export const ease = {
  out: [0.23, 1, 0.32, 1],
  inOut: [0.77, 0, 0.175, 1],
  drawer: [0.32, 0.72, 0, 1],
} as const;

/** An `ease` curve as a CSS easing string, for the Web Animations API. */
export const cssEase = (curve: readonly number[]) => `cubic-bezier(${curve.join(", ")})`;

/**
 * Springs, in Apple's two designer-facing parameters (bounce ≈ 1 − damping,
 * duration ≈ response). Critically damped by default; bounce only when the
 * user's gesture carried momentum into the motion.
 */
export const springs = {
  /** Default UI — no overshoot. */
  ui: { type: "spring", bounce: 0, duration: 0.4 },
  /** Sheets opened by a button press — no momentum, so no bounce. */
  sheet: { type: "spring", bounce: 0, duration: 0.35 },
  /**
   * A phone's bottom sheet: it travels the screen's height, not a side panel's width, and a hand watches it come
   * up, so it takes longer to settle (Netflix's and iOS's own take about half a second).
   */
  bottomSheet: { type: "spring", bounce: 0, duration: 0.5 },
  /**
   * The profile sheet and the page stepping back under it, as Netflix's (measured from its app: 48% of the way in
   * 68ms, 78% in 137ms, 93% in 204ms): a critically damped spring, ω 20/s.
   */
  profileSheet: { type: "spring", stiffness: 400, damping: 40, mass: 1 },
  /** A step settling into place (sign-in): a hint of overshoot, nothing more. */
  settle: { type: "spring", bounce: 0.15, duration: 0.45 },
  /** One panel of tabs giving way to the next (Episode Ratings' views): quick, no overshoot. */
  tabs: { type: "spring", bounce: 0, duration: 0.3 },
} satisfies Record<string, Transition>;

/**
 * Where a flick would come to rest. Apple's projection from Designing Fluid
 * Interfaces (exponential decay, not v²/2a). Velocity in px/s.
 */
export function project(velocity: number, decelerationRate = 0.998) {
  return ((velocity / 1000) * decelerationRate) / (1 - decelerationRate);
}

/** Progressive resistance past a boundary instead of a hard stop. */
export function rubberband(overshoot: number, dimension: number, constant = 0.55) {
  return (overshoot * dimension * constant) / (dimension + constant * Math.abs(overshoot));
}

/** The properties a browser can run on the compositor, off the main thread. */
const COMPOSITED = new Set(["offset", "transform", "opacity", "filter"]);

/**
 * `frames` as one animation of what the compositor can run (transform, opacity, filter) and, when there's anything
 * else (a morph's border-radius or clip-path), a second one of that. One property the compositor can't run keeps
 * the whole of an animation on the main thread, where the page mounting under a morph drops its frames; split, only
 * the corners wait on the main thread and the movement stays smooth.
 */
export function splitComposited(frames: Keyframe[]): Keyframe[][] {
  const pick = (keep: (k: string) => boolean) => frames.map((f) => Object.fromEntries(Object.entries(f).filter(([k]) => keep(k))) as Keyframe);
  const rest = pick((k) => k === "offset" || !COMPOSITED.has(k));
  return rest.some((f) => Object.keys(f).length > 1) ? [pick((k) => COMPOSITED.has(k)), rest] : [frames];
}
