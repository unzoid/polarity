import { cardAt } from "../lib/ui";
import type { Rect } from "./motion";

/**
 * Where a title sheet grows from: the poster (or other art) a finger just tapped. The phone shell's own art
 * carries `data-origin` on the box that should grow; the shared screens' cards are found as the big screens
 * find them (`cardAt`).
 */
export type Origin = Rect & { src?: string; el?: HTMLElement; radius: number; objectPosition?: string };

/** A tap this recent opened the sheet that comes next. */
const FRESH_MS = 900;
let last: { origin: Origin; at: number } | undefined;

function inlineObjectPosition(img: HTMLImageElement | undefined): string | undefined {
  if (!img) return undefined;
  const direct = img.style.objectPosition;
  if (direct && direct !== "50% 50%") return direct;
  const artX = img.style.getPropertyValue("--art-x").trim();
  if (artX && artX !== "50%") return `${artX} 50%`;
  return undefined;
}

function originOf(target: Element | null): Origin | undefined {
  const own = target?.closest<HTMLElement>("[data-origin]");
  if (own) {
    // Ignore clicks on nested interactive controls (e.g. Play / My List inside the hero card).
    const interactive = target?.closest("button, a");
    if (interactive && interactive !== own && own.contains(interactive)) return undefined;
    const r = own.getBoundingClientRect();
    if (r.width <= 0) return undefined;
    const img = own.querySelector("img");
    const loaded = img?.complete && img.naturalWidth > 0 ? img : undefined;
    return {
      x: r.left,
      y: r.top,
      w: r.width,
      h: r.height,
      src: loaded ? loaded.currentSrc || loaded.src : undefined,
      el: own,
      // Read radius from the declared attribute instead of triggering getComputedStyle on every click.
      radius: Number(own.dataset.origin) || 4,
      objectPosition: inlineObjectPosition(loaded),
    };
  }
  const card = cardAt(target);
  return card ? { x: card.x, y: card.y, w: card.w, h: card.h, src: card.src, el: card.el, radius: card.radius ?? 6 } : undefined;
}

/** Notes every tap's art, for the sheet it opens. */
export function watchOrigins() {
  const onClick = (e: MouseEvent) => {
    const origin = originOf(e.target instanceof Element ? e.target : null);
    last = origin ? { origin, at: performance.now() } : undefined;
  };
  document.addEventListener("click", onClick, true);
  return () => document.removeEventListener("click", onClick, true);
}

/** The art just tapped, once: the sheet opening now grows out of it. */
export function takeOrigin(): Origin | undefined {
  const fresh = last && performance.now() - last.at < FRESH_MS ? last.origin : undefined;
  last = undefined;
  return fresh;
}

/**
 * Where `origin` is now, for closing back into it: the row may have scrolled under the sheet. Undefined when
 * it's gone or off the screen, and the sheet just slides away instead.
 */
export function liveOrigin(origin: Origin | undefined): Origin | undefined {
  if (!origin?.el?.isConnected) return undefined;
  const r = origin.el.getBoundingClientRect();
  if (r.width <= 0 || r.bottom < 0 || r.top > window.innerHeight || r.right < 0 || r.left > window.innerWidth) return undefined;
  // Measure the card's true resting size (if :active or hover briefly scaled it during capture/close).
  const ow = origin.el.offsetWidth;
  const oh = origin.el.offsetHeight;
  const w = ow > 0 && Math.abs(ow - r.width) > 0.5 ? ow : r.width;
  const h = oh > 0 && Math.abs(oh - r.height) > 0.5 ? oh : r.height;
  const x = r.left + (r.width - w) / 2;
  const y = r.top + (r.height - h) / 2;
  const img = origin.el.querySelector("img") ?? undefined;
  return {
    ...origin,
    x,
    y,
    w,
    h,
    radius: origin.radius,
    objectPosition: inlineObjectPosition(img) ?? origin.objectPosition,
  };
}
