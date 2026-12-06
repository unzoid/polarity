/**
 * Lightweight theme & colour token reader for WebGL surfaces.
 * Reads `document.documentElement.dataset.theme` + `prefers-color-scheme` and
 * reacts to `polarity:themechange`, `MutationObserver(data-theme)`, and MQL change,
 * working identically both before and after `@frontend-core`'s `theme.ts` lands.
 */

export type ResolvedTheme = "light" | "dark";

let darkMql: MediaQueryList | null = null;
function getDarkMql(): MediaQueryList | null {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return null;
  if (!darkMql) darkMql = window.matchMedia("(prefers-color-scheme: dark)");
  return darkMql;
}

export function getResolvedTheme(): ResolvedTheme {
  if (typeof document !== "undefined") {
    const explicit = document.documentElement.dataset.theme;
    if (explicit === "dark" || explicit === "light") return explicit;
  }
  return getDarkMql()?.matches ? "dark" : "light";
}

const listeners = new Set<(theme: ResolvedTheme) => void>();
let initialized = false;
let lastTheme: ResolvedTheme = "light";

function notifyIfChanged() {
  const next = getResolvedTheme();
  if (next === lastTheme) return;
  lastTheme = next;
  for (const fn of listeners) fn(next);
}

function ensureWatching() {
  if (initialized || typeof window === "undefined") return;
  initialized = true;
  lastTheme = getResolvedTheme();

  const mql = getDarkMql();
  mql?.addEventListener("change", notifyIfChanged);

  if (typeof document !== "undefined") {
    document.addEventListener("polarity:themechange", notifyIfChanged);
    const mo = new MutationObserver(notifyIfChanged);
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "class"] });
  }
}

export function onThemeChange(cb: (theme: ResolvedTheme) => void): () => void {
  ensureWatching();
  listeners.add(cb);
  return () => {
    listeners.delete(cb);
  };
}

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

export function readNumberToken(style: CSSStyleDeclaration, name: string, fallback: number): number {
  const v = parseFloat(style.getPropertyValue(name));
  return Number.isFinite(v) ? v : fallback;
}

export function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return false;
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}
