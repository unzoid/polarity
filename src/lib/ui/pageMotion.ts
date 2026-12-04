import { useEffect, useState } from "react";
import type { Entry, TabRoute } from "../router";
import { warmCardGhost } from "./cardGhost";
import { CARD_CLOSE_MS, CARD_OPEN_MS } from "./cardMotion";
import { prefersReducedMotion } from "./reducedMotion";

const tabId = (route: TabRoute): string => (route.name === "discover" ? `discover:${route.type}` : route.name);

const ORDER = ["home", "discover:series", "discover:movie", "anime", "library", "calendar", "search"];
const PHONE_SETTLE = { tab: 420, fade: 220, push: 340, cardOpen: CARD_OPEN_MS + 20, cardClose: CARD_CLOSE_MS + 20 };
const DESKTOP_SETTLE = { tab: 210, fade: 190, push: 240 };

function settleOf(m: PageMotion, phone: boolean) {
  if (m.card) return m.dir === 1 ? PHONE_SETTLE.cardOpen : PHONE_SETTLE.cardClose;
  const s = phone ? PHONE_SETTLE : DESKTOP_SETTLE;
  return m.tab ? s.tab : m.dir === 0 ? s.fade : s.push;
}

export type CardRect = { x: number; y: number; w: number; h: number; src?: string; el?: HTMLElement; img?: HTMLImageElement; radius?: number };
export type PageMotion = { enter: number; leave: number; dir: -1 | 0 | 1; leaving?: Entry; card?: CardRect; tab?: boolean; go?: boolean };

let tapped: { rect: CardRect; at: number } | undefined;
const origins = new Map<number, CardRect>();
export const cardOrigin = (key: number): CardRect | undefined => (prefersReducedMotion() ? undefined : origins.get(key));

export function cardAt(target: Element | null): CardRect | undefined {
  const banner = target?.closest<HTMLElement>(".hero-card");
  const card = banner ?? target?.closest<HTMLElement>(".card");
  const frame = banner ?? card?.querySelector<HTMLElement>(".card-frame") ?? card;
  const r = frame?.getBoundingClientRect();
  if (!r || r.width <= 0) return undefined;
  const img = banner ? banner.querySelector<HTMLImageElement>('.hero-backdrop[data-current="true"]') : frame?.querySelector("img");
  const loaded = img?.complete && img.naturalWidth > 0 ? img : undefined;
  return { x: r.left, y: r.top, w: r.width, h: r.height, src: loaded ? loaded.currentSrc || loaded.src : undefined, el: frame ?? undefined, img: loaded, radius: banner ? 14 : 8 };
}

export function liveCard(card: CardRect): CardRect {
  const r = card.el?.isConnected ? card.el.getBoundingClientRect() : undefined;
  return r && r.width > 0 ? { ...card, x: r.left, y: r.top, w: r.width, h: r.height } : card;
}

export function watchCardTaps() {
  const warm = (target: EventTarget | null) => {
    const rect = cardAt(target instanceof Element ? target : null);
    if (rect?.src && rect.img) warmCardGhost(rect.src, rect.img);
    return rect;
  };
  const onDown = (e: PointerEvent) => void warm(e.target);
  const onClick = (e: MouseEvent) => { const rect = warm(e.target); tapped = rect ? { rect, at: performance.now() } : undefined; };
  document.addEventListener("pointerdown", onDown, { capture: true, passive: true });
  document.addEventListener("click", onClick, true);
  return () => { document.removeEventListener("pointerdown", onDown, true); document.removeEventListener("click", onClick, true); };
}

const isTitlePage = (e: Entry) => e.route.name === "detail" || e.route.name === "anime-detail";
let skipNextAt = -Infinity;
export const skipNextPageMotion = () => void (skipNextAt = performance.now());

type Seen = { top?: Entry; keys: number[]; root?: TabRoute; motion?: PageMotion };

export function usePageMotion(pages: Entry[], enabled: boolean, phone = false): PageMotion | undefined {
  const top = pages[pages.length - 1];
  const [seen, setSeen] = useState<Seen>(() => ({ top, keys: pages.map((e) => e.key), root: pages[0]?.route as TabRoute | undefined }));
  let now = seen;
  if (top?.key !== seen.top?.key) {
    now = { top, keys: pages.map((e) => e.key), root: pages[0]?.route as TabRoute | undefined };
    const skip = performance.now() - skipNextAt < 500 || (!phone && prefersReducedMotion());
    skipNextAt = -Infinity;
    if (enabled && top && seen.top && !skip) now.motion = motionOf(seen, seen.top, top, pages, phone);
    setSeen(now);
  }

  const [gone, setGone] = useState<Seen>();
  useEffect(() => {
    const motion = seen.motion;
    if (!motion) return;
    let live = true, timer = 0, frame = 0;
    const clear = () => setSeen((s) => (s === seen ? { ...s, motion: undefined } : s));
    const start = () => { if (!live) return; setGone(seen); timer = window.setTimeout(clear, settleOf(motion, phone)); };
    if (motion.card) start();
    else frame = requestAnimationFrame(() => (frame = requestAnimationFrame(start)));
    return () => { live = false; cancelAnimationFrame(frame); window.clearTimeout(timer); };
  }, [seen, phone]);

  return now.motion && { ...now.motion, go: !!now.motion.card || gone === now };
}

function motionOf(seen: Seen, prev: Entry, top: Entry, pages: Entry[], phone: boolean): PageMotion {
  const base = { enter: top.key, leave: prev.key };
  if (pages.some((e) => e.key === prev.key)) {
    for (const key of origins.keys()) if (!pages.some((e) => e.key === key)) origins.delete(key);
    const from = phone && tapped && performance.now() - tapped.at < 800 && isTitlePage(top) && !prefersReducedMotion() ? tapped.rect : undefined;
    if (from) origins.set(top.key, from);
    return { ...base, dir: 1, card: from };
  }
  if (seen.keys.includes(top.key))
    return { ...base, dir: -1, leaving: prev, card: phone && !prefersReducedMotion() ? origins.get(prev.key) : undefined };
  const from = seen.root ? ORDER.indexOf(tabId(seen.root)) : -1, to = ORDER.indexOf(tabId(pages[0].route as TabRoute));
  if (pages.length === 1 && from >= 0 && to >= 0 && from !== to) return { ...base, dir: to > from ? 1 : -1, leaving: prev, tab: true };
  return { ...base, dir: 0, leaving: prev };
}
