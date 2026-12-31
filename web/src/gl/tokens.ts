/** Reads the colours of styles.css for WebGL. */

/** Parse plain "#rrggbb" or "#rgb" into linear-ready 0..1 sRGB triplet. */
export function parseHexRgb(hex: string, fallback: string): [number, number, number] {
  const raw = (hex || fallback).trim().replace("#", "");
  let full = raw;
  if (full.length === 3) {
    full = full[0] + full[0] + full[1] + full[1] + full[2] + full[2];
  }
  const n = /^[0-9a-fA-F]{6}$/.test(full)
    ? parseInt(full, 16)
    : parseInt(fallback.replace("#", ""), 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

export function readColorToken(style: CSSStyleDeclaration, name: string, fallback: string): [number, number, number] {
  const v = style.getPropertyValue(name).trim();
  return parseHexRgb(v || fallback, fallback);
}

export function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return false;
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}
