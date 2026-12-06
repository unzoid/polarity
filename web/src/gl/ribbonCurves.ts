/**
 * Pure cubic ribbon geometry shared between the WebGL shader (`opticalRibbon.ts`)
 * and the sibling SVG trajectory overlay (`OpticalRibbon.tsx`).
 * Kept separate from `opticalRibbon.ts` so Vite code-splits all WebGL shader code cleanly.
 */

export const WARM_RIBBON_HALF_W = 0.14; // 28% of frame height (broad Founders band)
export const COOL_RIBBON_HALF_W = 0.13; // 26% of frame height (broad Founders band)

export function evalWarmRibbonY(x: number, breathe = 0): number {
  const t = Math.max(0, Math.min(1, x));
  const u = 1 - t;
  // Broad bowed warm band sweeping from lower-left through right-center crossing to upper-right
  const y =
    u * u * u * 0.96 +
    3 * u * u * t * 0.78 +
    3 * u * t * t * 0.34 +
    t * t * t * 0.12;
  return y + breathe * Math.sin(Math.PI * t);
}

export function evalCoolRibbonY(x: number, breathe = 0): number {
  const t = Math.max(0, Math.min(1, x));
  const u = 1 - t;
  // Broad bowed cool band crossing the warm band across the right 60% of the panel
  const y =
    u * u * u * 0.34 +
    3 * u * u * t * 0.38 +
    3 * u * t * t * 0.64 +
    t * t * t * 0.86;
  return y - breathe * Math.sin(Math.PI * t);
}
