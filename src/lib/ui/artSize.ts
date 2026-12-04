import { formFactor } from "../platform/formFactor";

export type TmdbSize = "w185" | "w300" | "w342" | "w500" | "w780" | "w1280" | "original";

const TMDB_WIDTH: Record<string, number> = { w45: 45, w92: 92, w154: 154, w185: 185, w300: 300, w342: 342, w500: 500, w780: 780, w1280: 1280, original: 3840 };

export function sizedArt(src: string | null | undefined, max: TmdbSize): string | undefined {
  if (!src || (!src.includes("image.tmdb.org") && !src.includes("images.metahub.space"))) return src ?? undefined;
  try {
    const u = new URL(src);
    const maxW = TMDB_WIDTH[max] ?? 3840;
    if (u.hostname === "image.tmdb.org") {
      const m = /^\/t\/p\/(w\d+|original)\//.exec(u.pathname);
      if (m && (TMDB_WIDTH[m[1]] ?? 3840) > maxW) {
        u.pathname = `/t/p/${max}/${u.pathname.slice(m[0].length)}`;
        return u.toString();
      }
      return src;
    }
    if (u.hostname === "images.metahub.space" && maxW <= 780) {
      const next = u.pathname.replace(/^\/(background|poster|logo)\/large\//, "/$1/medium/");
      if (next !== u.pathname) { u.pathname = next; return u.toString(); }
    }
    return src;
  } catch {
    return src;
  }
}

export function isSlowConnection(): boolean {
  const c = typeof navigator !== "undefined" ? (navigator as Navigator & { connection?: { saveData?: boolean; effectiveType?: string } }).connection : undefined;
  return !!c && (!!c.saveData || c.effectiveType === "slow-2g" || c.effectiveType === "2g" || c.effectiveType === "3g");
}

const devicePxWidth = () => (typeof window === "undefined" ? 1920 : window.innerWidth * Math.min(window.devicePixelRatio || 1, 2));

export const cardArtUrl = (src: string | null | undefined, shape: "poster" | "landscape") =>
  sizedArt(src, shape === "poster" ? "w342" : isSlowConnection() ? "w300" : "w780");

export const cardLogoUrl = (src: string | null | undefined) => sizedArt(src, "w300");

export const heroBackdropUrl = (src: string | null | undefined, phone = formFactor().form === "phone") =>
  sizedArt(src, phone || devicePxWidth() <= 900 || isSlowConnection() ? "w780" : "w1280");

export function detailBackdropUrl(src: string | null | undefined, phone = formFactor().form === "phone"): string | undefined {
  if (!src) return undefined;
  const pxW = devicePxWidth();
  return sizedArt(src, phone || pxW <= 900 || isSlowConnection() ? "w780" : pxW > 2560 ? "original" : "w1280");
}
