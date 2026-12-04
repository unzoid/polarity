import { splitComposited } from "./motion";
import type { CardRect } from "./pageMotion";

export const CARD_OPEN_MS = 480;
export const CARD_CLOSE_MS = 440;
export const CARD_CANCEL_EASE = "cubic-bezier(0.22, 1, 0.36, 1)";

const expEaseOut = (k: number, ms: number) => {
  const end = 1 - Math.exp((-k * ms) / 1000) || 1;
  return (t: number) => (1 - Math.exp((-k * t) / 1000)) / end;
};

const samples = (curve: (t: number) => number, ms: number, n = 40) =>
  Array.from({ length: n + 1 }, (_, i) => ({
    offset: i / n,
    p: i === 0 ? 0 : i === n ? 1 : Math.min(1, Math.max(0, curve((ms * i) / n))),
  }));

const fade = (from: number, to: number, t0: number, t1: number, ms: number): Keyframe[] => [
  { offset: 0, opacity: from },
  { offset: Math.min(1, Math.max(0, t0 / ms)), opacity: from },
  { offset: Math.min(1, Math.max(0, t1 / ms)), opacity: to },
  { offset: 1, opacity: to },
];

export function cardGeometry(card: CardRect, width: number, height: number) {
  const w = Math.max(1, width), h = Math.max(1, height);
  const sEnd = Math.min(1, Math.max(card.w / w, card.h / h));
  const mediaW = Math.min(w, card.w / sEnd), mediaH = Math.min(h, card.h / sEnd);
  const clipR = Math.max(0, w - mediaW), clipB = Math.max(0, h - mediaH);
  const mediaCover = Math.max(w / Math.max(1, mediaW), h / Math.max(1, mediaH));
  return { w, h, sEnd, mediaW, mediaH, clipR, clipB, mediaCover, cardRadius: card.radius ?? 8 };
}

function ghostLayers(ghost: HTMLElement | null | undefined, mediaW: number, mediaH: number, clipR: number) {
  const panel = ghost?.querySelector<HTMLElement>(":scope > .card-ghost-panel");
  const media = ghost?.querySelector<HTMLElement>(":scope > .card-ghost-media");
  const soft = media?.querySelector<HTMLElement>(":scope > .card-ghost-soft");
  const sharp = media?.querySelector<HTMLElement>(":scope > .card-ghost-sharp");
  if (media) {
    media.style.width = `${mediaW.toFixed(2)}px`;
    media.style.height = `${mediaH.toFixed(2)}px`;
    media.style.transformOrigin = clipR > 0 ? "0% 50%" : "50% 0%";
  }
  return { panel, media, soft, sharp };
}

const cornerRadius = (k: number, s: number, cardRadius: number) =>
  k <= 0.001 ? 0 : (Math.min(1, k * 10) * (cardRadius * k + 40 * (1 - k))) / Math.max(0.05, s);

const mediaScaleAt = (k: number, g: ReturnType<typeof cardGeometry>) =>
  Math.max(1, Math.max(1, g.w - g.clipR * k) / Math.max(1, g.mediaW), Math.max(1, g.h - g.clipB * k) / Math.max(1, g.mediaH));

const makeRunner = (opts: KeyframeAnimationOptions) => {
  const animations: Animation[] = [];
  const play = (el: HTMLElement | null | undefined, frames: Keyframe[]) => {
    if (el) for (const part of splitComposited(frames)) animations.push(el.animate(part, opts));
  };
  return { animations, play };
};

type Parts = { page: HTMLElement; scrim: HTMLElement | null; card: CardRect; open: boolean; width: number; height: number };

export function playCardMotion({ page, scrim, card, open, width, height }: Parts): () => void {
  if (typeof page.animate !== "function") return () => {};
  const g = cardGeometry(card, width, height), ms = open ? CARD_OPEN_MS : CARD_CLOSE_MS;
  const pts = samples(expEaseOut(open ? 8.4 : 8.2, ms), ms, 40);
  const slot = card.el?.isConnected ? card.el : null;
  if (slot) slot.style.visibility = "hidden";

  const ghost = page.querySelector<HTMLElement>(":scope > .card-ghost");
  const { panel, media, soft, sharp } = ghostLayers(ghost, g.mediaW, g.mediaH, g.clipR);
  const { animations, play } = makeRunner({ duration: ms, easing: "linear", fill: "both" });

  play(page, pts.map(({ offset, p }) => {
    const k = open ? 1 - p : p, s = 1 - (1 - g.sEnd) * k;
    return {
      offset,
      transform: `translate3d(${(card.x * k).toFixed(2)}px, ${(card.y * k).toFixed(2)}px, 0) scale(${s.toFixed(4)})`,
      clipPath: `inset(0px ${(g.clipR * k).toFixed(2)}px ${(g.clipB * k).toFixed(2)}px 0px round ${cornerRadius(k, s, g.cardRadius).toFixed(2)}px)`,
    };
  }));
  if (media) play(media, pts.map(({ offset, p }) => ({ offset, transform: `scale(${mediaScaleAt(open ? 1 - p : p, g).toFixed(4)})` })));

  if (open) {
    play(panel, fade(1, 1, 0, ms, ms)); play(sharp, fade(1, 0, 8, 65, ms));
    play(soft, fade(1, 0, 155, 320, ms)); play(ghost, fade(1, 0, 165, 370, ms)); play(scrim, fade(0, 0.72, 0, 210, ms));
  } else {
    play(ghost, fade(1, 1, 0, ms, ms)); play(panel, fade(0, 1, 65, 160, ms));
    play(soft, fade(0, 1, 75, 175, ms)); play(sharp, fade(0, 1, 185, 345, ms)); play(scrim, fade(0.72, 0, 0, 280, ms));
  }
  return () => { animations.forEach((a) => a.cancel()); if (slot) slot.style.removeProperty("visibility"); };
}

export type CardRelease = {
  page: HTMLElement; scrim: HTMLElement | null; ghost: HTMLElement | null; card: CardRect; width: number; height: number;
  from: { x: number; y: number; scale: number; radius: number; scrimOpacity: number }; velocity: number;
};

export function playCardRelease({ page, scrim, ghost, card, width, height, from, velocity }: CardRelease): { ms: number; animations: Animation[] } {
  const g = cardGeometry(card, width, height);
  const remain = Math.max(0.25, Math.min(1, (from.scale - g.sEnd) / Math.max(0.01, 1 - g.sEnd)));
  const speedBoost = Math.min(0.26, Math.max(0, velocity) / 4000);
  const ms = Math.round(Math.max(280, Math.min(CARD_CLOSE_MS, CARD_CLOSE_MS * (0.64 + 0.36 * remain) * (1 - speedBoost))));
  if (typeof page.animate !== "function") return { ms, animations: [] };

  const pts = samples(expEaseOut(8.2 + Math.min(3.2, Math.max(0, velocity) / 600), ms), ms, 36);
  const { panel, media, soft, sharp } = ghostLayers(ghost, g.mediaW, g.mediaH, g.clipR);
  const { animations, play } = makeRunner({ duration: ms, easing: "linear", fill: "forwards" });
  const endRadius = g.cardRadius / Math.max(0.05, g.sEnd);

  play(page, pts.map(({ offset, p }) => ({
    offset,
    transform: `translate3d(${(from.x + (card.x - from.x) * p).toFixed(2)}px, ${(from.y + (card.y - from.y) * p).toFixed(2)}px, 0) scale(${(from.scale + (g.sEnd - from.scale) * p).toFixed(4)})`,
    clipPath: `inset(0px ${(g.clipR * p).toFixed(2)}px ${(g.clipB * p).toFixed(2)}px 0px round ${(from.radius + (endRadius - from.radius) * p).toFixed(2)}px)`,
  })));
  if (media) play(media, pts.map(({ offset, p }) => ({ offset, transform: `scale(${mediaScaleAt(p, g).toFixed(4)})` })));

  play(ghost, fade(1, 1, 0, ms, ms)); play(panel, fade(0, 1, ms * 0.1, ms * 0.38, ms));
  play(soft, fade(0, 1, ms * 0.12, ms * 0.42, ms)); play(sharp, fade(0, 1, ms * 0.44, ms * 0.82, ms));
  play(scrim, fade(from.scrimOpacity, 0, 0, ms * 0.72, ms));
  return { ms, animations };
}
