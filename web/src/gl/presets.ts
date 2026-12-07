import type { JSX } from "solid-js";

export type StagePresetName = "hero" | "oblique" | "oblique-left" | "macro" | "flat";

export type StagePreset = {
  readonly yaw: number;
  readonly pitch: number;
  readonly roll: number;
  readonly fov: number;
  readonly zoom: number;
  readonly focusBand: number;
  readonly maxCoc: number;
  /** Target position of `focus` inside the stage in normalized [0..1] stage coordinates. */
  readonly target: readonly [number, number];
};

/**
 * Exact camera presets from design-spec.md §4.4.
 * Angles in degrees, vertical FOV in degrees, maxCoc in CSS px at 1440px viewport width.
 */
export const STAGE_PRESETS: Record<StagePresetName, StagePreset> = {
  hero: {
    yaw: -14,
    pitch: 22,
    roll: 5,
    fov: 26,
    zoom: 1.08,
    focusBand: 0.14,
    maxCoc: 15,
    target: [0.38, 0.48],
  },
  oblique: {
    yaw: -26,
    pitch: 44,
    roll: 13,
    fov: 30,
    zoom: 1.55,
    focusBand: 0.12,
    maxCoc: 20,
    target: [0.5, 0.5],
  },
  "oblique-left": {
    yaw: 24,
    pitch: 40,
    roll: -11,
    fov: 30,
    zoom: 1.45,
    focusBand: 0.13,
    maxCoc: 18,
    target: [0.5, 0.5],
  },
  macro: {
    yaw: 12,
    pitch: 14,
    roll: -2,
    fov: 20,
    zoom: 1.45,
    focusBand: 0.14,
    maxCoc: 18,
    target: [0.3, 0.72],
  },
  flat: {
    yaw: 0,
    pitch: 6,
    roll: 0,
    fov: 22,
    zoom: 1.0,
    focusBand: 0.55,
    maxCoc: 3.5,
    target: [0.5, 0.5],
  },
};

/**
 * Responsive breakpoint adjustment (§4.4):
 * - < 640px: every preset becomes `flat` (keeping focus point).
 * - 640..1023px: multiply yaw/pitch/roll and maxCoc by 0.6.
 * - >= 1024px: full preset.
 */
export function resolveStagePreset(preset: StagePresetName, viewportWidth: number): StagePreset {
  if (viewportWidth < 640) {
    return STAGE_PRESETS.flat;
  }
  const base = STAGE_PRESETS[preset];
  if (viewportWidth < 1024) {
    return {
      ...base,
      yaw: base.yaw * 0.6,
      pitch: base.pitch * 0.6,
      roll: base.roll * 0.6,
      maxCoc: base.maxCoc * 0.6,
      target: preset === "hero" ? [0.46, 0.5] : base.target,
    };
  }
  return base;
}

/**
 * Compute camera distance D (in CSS px) from stage height and vertical FOV (degrees).
 * Matches both CSS `perspective: Dpx` and WebGL ray-plane projection.
 */
export function perspectiveDistance(stageHeight: number, fovDeg: number): number {
  const halfRad = (fovDeg * Math.PI) / 360;
  return Math.max(200, (stageHeight * 0.5) / Math.tan(halfRad));
}

/**
 * Compute base plane dimensions (CSS px) inside a stage of (stageW, stageH)
 * preserving the screenshot's intrinsic aspect ratio, with a modest ~6% margin
 * so flat/low-zoom planes sit cleanly inside the stage.
 */
export function computePlaneSize(
  stageW: number,
  stageH: number,
  shotW: number,
  shotH: number,
  preset: StagePresetName,
): { planeW: number; planeH: number } {
  const shotAspect = shotW > 0 && shotH > 0 ? shotW / shotH : 1.6;
  const stageAspect = stageW > 0 && stageH > 0 ? stageW / stageH : 1.6;

  // Consistent breathing margin; macro uses 0.72 so at zoom 1.45 the tilted TV plane
  // shows >=8% DitherField cleanly above AND to the left while bleeding off right/bottom (#27 S3).
  const margin = preset === "hero" ? 0.9 : preset === "macro" ? 0.72 : 0.88;
  const maxW = stageW * margin;
  const maxH = stageH * margin;

  if (shotAspect > stageAspect) {
    const planeW = maxW;
    return { planeW, planeH: planeW / shotAspect };
  }
  const planeH = maxH;
  return { planeW: planeH * shotAspect, planeH };
}

/**
 * Compute stage-centered target (targetX, targetY) in CSS px where `focus` sits in 3D space.
 * Guarantees:
 * - `flat` (phones < 640px): plane sits cleanly centered with zero awkward clipping.
 * - `hero`: left & top rounded bezels stay inside the stage box while bottom & right bleed cleanly.
 * - `oblique` / `oblique-left` / `macro`: ~7% DitherField frame margin on the focus side, bleeding off opposite edges.
 * Used identically by both `presetToCss` and `opticalStage.ts` so CSS->WebGL crossfade has zero geometry shift.
 */
export function computeFocusTarget(
  preset: StagePresetName,
  cfg: StagePreset,
  focus: readonly [number, number],
  stageW: number,
  stageH: number,
  planeW: number,
  planeH: number,
): { targetX: number; targetY: number } {
  // Full-frame flat preset on phones: keep the entire screenshot centered cleanly.
  if (cfg.zoom <= 1.02) {
    return {
      targetX: (focus[0] - 0.5) * planeW,
      targetY: (focus[1] - 0.5) * planeH,
    };
  }

  const cosYaw = Math.cos((cfg.yaw * Math.PI) / 180);
  const cosPitch = Math.cos((cfg.pitch * Math.PI) / 180);
  const leftSpan = focus[0] * planeW * cfg.zoom * cosYaw;
  const rightSpan = (1 - focus[0]) * planeW * cfg.zoom * cosYaw;
  const topSpan = focus[1] * planeH * cfg.zoom * cosPitch;
  const botSpan = (1 - focus[1]) * planeH * cfg.zoom * cosPitch;

  let targetU = cfg.target[0];
  let targetV = cfg.target[1];

  if (preset === "hero") {
    // At >=1024px Hero positions this stage at left:30%, top:50% beside the cols 1-7 copy block.
    // Push the window's left bezel cleanly past the "Source on GitHub" CTA & lede (~22% inside stage)
    // while letting the right and bottom edges bleed cleanly off the hero frame.
    const isDesktopHero = stageW >= 780 && cfg.zoom > 1.02;
    const leftMargin = isDesktopHero ? 0.22 : 0.05;
    const topMargin = isDesktopHero ? 0.1 : 0.06;
    const minLeftU = leftMargin + leftSpan / Math.max(stageW, 1);
    const minTopV = topMargin + topSpan / Math.max(stageH, 1);
    targetU = Math.max(targetU, minLeftU);
    targetV = Math.max(targetV, minTopV);
  } else if (preset === "macro") {
    // Ensure >=9% DitherField shows cleanly both ABOVE and LEFT of the tilted TV screen (#27 S3),
    // accounting for perspective foreshortening along the receding top edge.
    const d = perspectiveDistance(stageH, cfg.fov);
    const sinPitch = Math.sin((cfg.pitch * Math.PI) / 180);
    const topZ = focus[1] * planeH * cfg.zoom * sinPitch;
    const topPersp = d / Math.max(d + topZ, 1);
    const effTopSpan = topSpan * topPersp;
    const minLeftU = 0.095 + leftSpan / Math.max(stageW, 1);
    const minTopV = 0.095 + effTopSpan / Math.max(stageH, 1);
    targetU = Math.max(targetU, minLeftU);
    targetV = Math.max(targetV, minTopV);
  } else {
    // Chapters: prevent >7% empty void on the focus side while keeping ~7% breathing margin.
    const maxGap = 0.07;
    const leftEdge = targetU - leftSpan / Math.max(stageW, 1);
    const rightEdge = targetU + rightSpan / Math.max(stageW, 1);
    if (leftEdge > maxGap && rightEdge > 1 - maxGap) {
      targetU -= leftEdge - maxGap;
    } else if (rightEdge < 1 - maxGap && leftEdge < maxGap) {
      targetU += 1 - maxGap - rightEdge;
    }

    const topEdge = targetV - topSpan / Math.max(stageH, 1);
    const botEdge = targetV + botSpan / Math.max(stageH, 1);
    if (topEdge > maxGap && botEdge > 1 - maxGap) {
      targetV -= topEdge - maxGap;
    } else if (botEdge < 1 - maxGap && topEdge < maxGap) {
      targetV += 1 - maxGap - botEdge;
    }
  }

  return {
    targetX: (targetU - 0.5) * stageW,
    targetY: (targetV - 0.5) * stageH,
  };
}

export type PresetCssOptions = {
  /** Normalized [u, v] focus point on the screenshot (default [0.5, 0.5]). */
  focus?: readonly [number, number];
  /** Viewport width in CSS px for responsive scaling (default 1440). */
  viewportWidth?: number;
  /** Stage box width/height in CSS px for exact perspective/translation match. */
  stageWidth?: number;
  stageHeight?: number;
  /** Intrinsic screenshot width/height. */
  shotWidth?: number;
  shotHeight?: number;
};

/**
 * Exported CSS 3D fallback helper (§4.4 / §9).
 * Computes the exact perspective + rotateZ/X/Y + scale transform matching the WebGL camera,
 * so the cross-fade from CSS <img> to WebGL canvas happens on identical geometry.
 */
export function presetToCss(preset: StagePresetName, opts: PresetCssOptions = {}): {
  perspective: string;
  transform: string;
  transformOrigin: string;
  containerStyle: JSX.CSSProperties;
  planeStyle: JSX.CSSProperties;
} {
  const vw = opts.viewportWidth ?? (typeof window !== "undefined" ? window.innerWidth : 1440);
  const cfg = resolveStagePreset(preset, vw);
  const focus = opts.focus ?? [0.5, 0.5];
  const stageW = opts.stageWidth ?? 1200;
  const stageH = opts.stageHeight ?? 750;
  const shotW = opts.shotWidth ?? 1600;
  const shotH = opts.shotHeight ?? 1000;

  const d = perspectiveDistance(stageH, cfg.fov);
  const { planeW, planeH } = computePlaneSize(stageW, stageH, shotW, shotH, preset);

  const { targetX, targetY } = computeFocusTarget(preset, cfg, focus, stageW, stageH, planeW, planeH);
  const tx = targetX - (focus[0] - 0.5) * planeW;
  const ty = targetY - (focus[1] - 0.5) * planeH;

  const perspective = `${d.toFixed(1)}px`;
  const transformOrigin = `${(focus[0] * 100).toFixed(2)}% ${(focus[1] * 100).toFixed(2)}%`;
  const transform = `translate3d(${tx.toFixed(2)}px, ${ty.toFixed(2)}px, 0px) rotateZ(${cfg.roll.toFixed(2)}deg) rotateX(${cfg.pitch.toFixed(2)}deg) rotateY(${cfg.yaw.toFixed(2)}deg) scale(${cfg.zoom.toFixed(3)})`;

  return {
    perspective,
    transform,
    transformOrigin,
    containerStyle: {
      perspective,
      "perspective-origin": "50% 50%",
    },
    planeStyle: {
      width: `${planeW.toFixed(2)}px`,
      height: `${planeH.toFixed(2)}px`,
      "transform-origin": transformOrigin,
      transform,
    },
  };
}
