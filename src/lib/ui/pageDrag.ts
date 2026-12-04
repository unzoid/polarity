import type { BackDrag } from "../platform/back";
import { cardGhostParts } from "./cardGhost";
import { CARD_CANCEL_EASE, playCardRelease } from "./cardMotion";
import { liveCard, skipNextPageMotion, type CardRect } from "./pageMotion";

export const DRAG_SETTLE_MS = 220;
const UNDER_FROM = 0.3, CARD_SHRINK = 0.24, CARD_FOLLOW = 0.42, CARD_DRAG_RADIUS = 38, SCRIM_MAX = 0.72;
const CLEAR_PROPS = ["transform", "transform-origin", "border-radius", "clip-path", "--drag-in"] as const;

export type DragPages = { top: HTMLElement; under: HTMLElement; card?: CardRect; scrim?: HTMLElement | null };
type HeldDrag = DragPages & { width: number; height: number; x: number; y: number; scale: number; scrimOpacity: number };

export function pageDrag(pages: () => DragPages | null, back: () => void, later: (fn: () => void, ms: number) => unknown = setTimeout): BackDrag {
  let held: HeldDrag | null = null;
  let settling = false;
  let running: Animation[] = [];

  const setScrim = (p: DragPages, progress: number) => {
    const op = Math.max(0, Math.min(SCRIM_MAX, SCRIM_MAX * (1 - progress)));
    if (p.scrim) p.scrim.style.opacity = op.toFixed(3);
    else p.under.style.setProperty("--drag-in", String(progress));
    return op;
  };

  const place = (x: number, width: number) => {
    if (!held) return;
    const at = Math.min(Math.max(x, 0), width), prog = width > 0 ? at / width : 0;
    if (held.card) {
      const s = 1 - CARD_SHRINK * prog, r = (n: number) => Math.round(n * 10) / 10;
      held.x = r(at * CARD_FOLLOW + ((1 - s) * width) / 2);
      held.y = r(((1 - s) * held.height) / 2.4);
      held.scale = Math.round(s * 1000) / 1000;
      held.top.style.transform = `translate3d(${held.x}px, ${held.y}px, 0) scale(${held.scale})`;
    } else {
      held.top.style.transform = `translate3d(${at}px, 0, 0)`;
      held.under.style.transform = `translate3d(${Math.round((at - width) * UNDER_FROM * 10) / 10}px, 0, 0)`;
    }
    held.scrimOpacity = setScrim(held, prog);
  };

  const clear = (p: DragPages) => {
    for (const el of [p.top, p.under]) {
      delete el.dataset.drag; delete el.dataset.dragSettle; delete el.dataset.dragScrim;
      for (const prop of CLEAR_PROPS) el.style.removeProperty(prop);
    }
    p.card?.el?.style.removeProperty("visibility");
    if (p.scrim) { delete p.scrim.dataset.dragSettle; delete p.scrim.dataset.dragActive; p.scrim.style.removeProperty("opacity"); }
    running.forEach((a) => a.cancel());
    running = [];
    p.top.querySelector(":scope > .card-ghost[data-drag-ghost]")?.remove();
  };

  const settleCard = (p: HeldDrag, tapped: CardRect, goBack: boolean, velocity: number): number => {
    const finishUnder = (val: string) => {
      if (!p.scrim) { p.under.dataset.dragSettle = ""; p.under.style.setProperty("--drag-in", val); }
    };
    if (goBack) {
      const card = liveCard(tapped);
      let ghost: HTMLElement | null = null;
      if (card.src) {
        ghost = document.createElement("div");
        ghost.className = "card-ghost";
        ghost.dataset.dragGhost = "";
        ghost.setAttribute("aria-hidden", "true");
        const parts = cardGhostParts(card.src, card.img);
        ghost.append(parts.panel, parts.media);
        p.top.append(ghost);
      }
      p.top.style.removeProperty("border-radius");
      const { ms, animations } = playCardRelease({
        page: p.top, scrim: p.scrim ?? null, ghost, card, width: p.width, height: p.height,
        from: { x: p.x, y: p.y, scale: p.scale, radius: CARD_DRAG_RADIUS, scrimOpacity: p.scrimOpacity },
        velocity,
      });
      running.push(...animations);
      finishUnder("1");
      return ms;
    }
    if (typeof p.top.animate === "function") {
      const opts = { duration: DRAG_SETTLE_MS, easing: CARD_CANCEL_EASE, fill: "forwards" as const };
      running.push(p.top.animate([
        { transform: p.top.style.transform || `translate3d(${p.x}px, ${p.y}px, 0) scale(${p.scale})` },
        { transform: "translate3d(0px, 0px, 0) scale(1)" },
      ], opts));
      if (p.scrim) running.push(p.scrim.animate([{ opacity: p.scrimOpacity }, { opacity: SCRIM_MAX }], opts));
    }
    finishUnder("0");
    return DRAG_SETTLE_MS;
  };

  return {
    begin() {
      if (held || settling) return false;
      const p = pages();
      if (!p) return false;
      const box = p.top.getBoundingClientRect();
      held = { ...p, width: box.width || window.innerWidth, height: box.height || window.innerHeight, x: 0, y: 0, scale: 1, scrimOpacity: SCRIM_MAX };
      p.top.dataset.drag = p.card ? "card" : "top";
      p.under.dataset.drag = "under";
      if (p.scrim) { p.under.dataset.dragScrim = ""; p.scrim.dataset.dragActive = p.card ? "card" : "slide"; p.scrim.style.opacity = String(SCRIM_MAX); }
      if (p.card) {
        p.top.style.transformOrigin = "0 0";
        p.top.style.borderRadius = `${CARD_DRAG_RADIUS}px`;
        if (p.card.el?.isConnected) p.card.el.style.visibility = "hidden";
      }
      return true;
    },
    move: (x, width) => { if (held) place(x, width || held.width); },
    end(goBack, velocity = 0) {
      const p = held;
      if (!p) return;
      settling = true; held = null;
      let settleMs = DRAG_SETTLE_MS;
      if (p.card) settleMs = settleCard(p, p.card, goBack, velocity);
      else {
        p.top.dataset.dragSettle = ""; p.under.dataset.dragSettle = "";
        if (p.scrim) p.scrim.dataset.dragSettle = "";
        void p.top.offsetWidth;
        held = p; place(goBack ? p.width : 0, p.width); held = null;
      }
      later(() => {
        settling = false;
        if (goBack) {
          p.card?.el?.style.removeProperty("visibility");
          skipNextPageMotion();
          back();
          later(() => clear(p), 16);
        } else clear(p);
      }, settleMs);
    },
  };
}
