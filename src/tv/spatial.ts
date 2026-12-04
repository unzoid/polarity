import { glideScroll } from "./follow";

export type Dir = "up" | "down" | "left" | "right";
export const KEY_DIRS: Record<string, Dir> = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right" };
const FOCUSABLE = "button, a[href], input, select, textarea, [tabindex]";
const memory = new WeakMap<Element, HTMLElement>();

const navigableInActiveTree = (el: HTMLElement, r: DOMRect) =>
  !(el as HTMLButtonElement).disabled && el.tabIndex >= 0 && !!r.width && !!r.height && el.checkVisibility({ visibilityProperty: true });

export const isNavigable = (el: Element): el is HTMLElement =>
  el instanceof HTMLElement && !el.closest("[inert]") && navigableInActiveTree(el, el.getBoundingClientRect());

function focusablesIn(root: ParentNode): HTMLElement[] {
  if (root instanceof Element && root.closest("[inert]")) return [];
  const out: HTMLElement[] = [];
  const pushAll = (node: ParentNode) => node.querySelectorAll(FOCUSABLE).forEach((el) => el instanceof HTMLElement && out.push(el));
  if (!root.querySelector("[inert]")) return (pushAll(root), out);
  const collect = (node: Element) => {
    if (node.hasAttribute("inert")) return;
    if (node instanceof HTMLElement && node.matches(FOCUSABLE)) out.push(node);
    if (!node.querySelector("[inert]")) return pushAll(node);
    for (let c = node.firstElementChild; c; c = c.nextElementSibling) collect(c);
  };
  if (root instanceof Element) collect(root);
  else for (let c = root.firstElementChild; c; c = c.nextElementSibling) collect(c);
  return out;
}

export const navigables = (root: ParentNode): HTMLElement[] => focusablesIn(root).filter((el) => navigableInActiveTree(el, el.getBoundingClientRect()));

export function activeScope(): HTMLElement | null {
  const scopes = [...document.querySelectorAll<HTMLElement>("[data-nav-scope]")].filter((s) => !s.closest("[inert]") && s.checkVisibility({ visibilityProperty: true }));
  return scopes.at(-1) ?? null;
}

export function remember(el: HTMLElement) {
  for (let g = el.parentElement?.closest("[data-nav-memory]"); g; g = g.parentElement?.closest("[data-nav-memory]")) memory.set(g, el);
}

export function landingIn(root: Element): HTMLElement | null {
  const home = root.querySelector("[data-nav-home]");
  const inHome = home && home !== root ? landingIn(home) : null;
  if (inHome) return inHome;
  const first = (sel: string) => [...root.querySelectorAll(sel)].find((el): el is HTMLElement => isNavigable(el) && !el.hasAttribute("data-nav-loading")) ?? null;
  const mem = memory.get(root);
  const recalled = mem?.isConnected && root.contains(mem) && isNavigable(mem) ? mem : null;
  if (root.hasAttribute("data-nav-prefer-entry")) return first("[data-nav-entry]") ?? recalled ?? navigables(root)[0] ?? null;
  return recalled ?? first("[data-nav-default]") ?? first("[data-nav-entry]") ?? navigables(root).find((el) => !el.hasAttribute("data-nav-loading")) ?? null;
}

const gap = (a1: number, a2: number, b1: number, b2: number) => Math.max(0, b1 - a2, a1 - b2);

function score(a: DOMRect, b: DOMRect, dir: Dir) {
  const horiz = dir === "left" || dir === "right", fwd = dir === "right" || dir === "down";
  const acx = (a.left + a.right) / 2, acy = (a.top + a.bottom) / 2, bcx = (b.left + b.right) / 2, bcy = (b.top + b.bottom) / 2;
  const aMid = horiz ? acx : acy, bMid = horiz ? bcx : bcy;
  const aStart = horiz ? a.left : a.top, aEnd = horiz ? a.right : a.bottom, bStart = horiz ? b.left : b.top, bEnd = horiz ? b.right : b.bottom;
  if (fwd ? bMid <= aMid || bStart < aMid : bMid >= aMid || bEnd > aMid) return Infinity;
  const along = Math.max(0, fwd ? bStart - aEnd : aStart - bEnd);
  const side = horiz ? gap(a.top, a.bottom, b.top, b.bottom) : gap(a.left, a.right, b.left, b.right);
  return along + side * 3 + Math.abs(horiz ? bcy - acy : bcx - acx) * 0.05;
}

export function nearest(from: HTMLElement, candidates: HTMLElement[], dir: Dir, accept?: (el: HTMLElement, box: DOMRect) => boolean) {
  const boxes = new Map<Element, DOMRect>();
  const boxOf = (el: Element) => boxes.get(el) ?? (boxes.set(el, el.getBoundingClientRect()), boxes.get(el)!);
  const group = dir === "left" || dir === "right" ? null : from.closest("[data-nav-group]");
  return (group && nearestOf(from, candidates.filter((c) => group.contains(c)), dir, boxOf, accept)) || nearestOf(from, candidates, dir, boxOf, accept);
}

function nearestOf(from: HTMLElement, candidates: HTMLElement[], dir: Dir, boxOf: (el: Element) => DOMRect, accept?: (el: HTMLElement, box: DOMRect) => boolean): HTMLElement | null {
  const a = boxOf(from), horizontal = dir === "left" || dir === "right";
  const inRail = horizontal && !!from.closest("[data-nav-rail], [data-nav-lock-x], .tv .people");
  const fromRow = inRail ? from.closest("[data-nav-row]") : null;
  const pool = fromRow ? candidates.filter((el) => fromRow.contains(el)) : candidates;
  let best: HTMLElement | null = null, bestScore = Infinity;
  for (const el of pool) {
    if (el === from || el.contains(from) || from.contains(el)) continue;
    if (inRail && !fromRow) {
      const row = el.closest("[data-nav-row]");
      if (row && !row.contains(from)) {
        const rr = boxOf(row);
        if (rr.width > 0 && rr.height > 0 && gap(a.top, a.bottom, rr.top - 24, rr.bottom + 24) > 0) continue;
      }
    }
    const b = boxOf(el);
    if (inRail && gap(a.top, a.bottom, b.top, b.bottom) > 0) continue;
    const s = score(a, b, dir);
    if (s < bestScore && (!accept || accept(el, b))) {
      bestScore = s;
      best = el;
    }
  }
  return horizontal || !best ? best : adjacentRow(from, best, candidates, dir, boxOf, accept);
}

function adjacentRow(from: HTMLElement, best: HTMLElement, candidates: HTMLElement[], dir: Dir, boxOf: (el: Element) => DOMRect, accept?: (el: HTMLElement, box: DOMRect) => boolean): HTMLElement | null {
  const bestRow = best.closest("[data-nav-row]");
  if (!bestRow || bestRow.contains(from)) return best;
  const a = boxOf(from), mid = (a.top + a.bottom) / 2;
  const distance = (row: Element) => {
    const r = boxOf(row);
    return dir === "down" ? (r.top >= mid ? r.top - a.bottom : Infinity) : r.bottom <= mid ? a.top - r.bottom : Infinity;
  };
  const limit = distance(bestRow);
  const nearer = new Map<Element, { distance: number; cards: HTMLElement[] } | null>();
  for (const el of candidates) {
    const row = el.closest("[data-nav-row]");
    if (!row || row === bestRow || row.contains(from)) continue;
    if (!nearer.has(row)) {
      const d = distance(row);
      nearer.set(row, d < limit ? { distance: d, cards: [] } : null);
    }
    nearer.get(row)?.cards.push(el);
  }
  for (const row of [...nearer.values()].filter((r) => r !== null).sort((x, y) => x.distance - y.distance)) {
    const hit = nearestOf(from, row.cards, dir, boxOf, accept);
    if (hit) return hit;
  }
  return best;
}

function resolveEntry(from: HTMLElement, target: HTMLElement) {
  let entered: Element | null = null;
  for (let g = target.closest("[data-nav-memory]"); g; g = g.parentElement?.closest("[data-nav-memory]") ?? null) if (!g.contains(from)) entered = g;
  return (entered && landingIn(entered)) ?? target;
}

export function move(dir: Dir): boolean {
  const scope = activeScope();
  if (!scope) return false;
  const current = document.activeElement;
  if (!(current instanceof HTMLElement) || current === document.body || !scope.contains(current)) {
    const first = landingIn(scope);
    if (first) focusEl(first);
    return !!first;
  }
  const target = nearest(current, focusablesIn(scope), dir, navigableInActiveTree);
  if (!target) return false;
  focusEl(resolveEntry(current, target));
  return true;
}

export function refocusNear(place: DOMRect) {
  requestAnimationFrame(() => {
    const active = document.activeElement;
    if (active instanceof HTMLElement && active !== document.body) return;
    const scope = activeScope();
    if (!scope) return;
    let best: HTMLElement | null = null, bestDistance = Infinity;
    for (const el of navigables(scope)) {
      const r = el.getBoundingClientRect(), d = Math.hypot(r.left - place.left, r.top - place.top);
      if (d < bestDistance) ((bestDistance = d), (best = el));
    }
    if (best) focusEl(best, false);
  });
}

export function focusEl(el: HTMLElement, smooth = true) {
  if (el.closest('.tv-browse[data-layout="shelves"]')) return (el.focus({ preventScroll: true }), reveal(el, smooth));
  const plan = planReveal(el);
  el.focus({ preventScroll: true });
  applyReveal(plan, smooth);
}

function offsetWithin(el: HTMLElement, ancestor: HTMLElement) {
  let left = 0, top = 0, node: HTMLElement | null = el;
  while (node && node !== ancestor) {
    left += node.offsetLeft;
    top += node.offsetTop;
    const parent = node.offsetParent as HTMLElement | null;
    if (parent && !ancestor.contains(parent) && parent !== ancestor) {
      const a = ancestor.getBoundingClientRect(), r = el.getBoundingClientRect();
      return { left: r.left - a.left + ancestor.scrollLeft, top: r.top - a.top + ancestor.scrollTop };
    }
    node = parent;
  }
  return { left, top };
}

type RevealStep = { box: HTMLElement; axis: "x" | "y"; to: number; max: number };

function planReveal(el: HTMLElement): RevealStep[] {
  const steps: RevealStep[] = [];
  const rail = el.closest<HTMLElement>("[data-nav-rail], .tv .people");
  if (rail) {
    const card = [...rail.children].find((c) => c.contains(el)) as HTMLElement | undefined;
    const start = parseFloat(getComputedStyle(rail).scrollPaddingInlineStart) || 0;
    if (card) steps.push({ box: rail, axis: "x", to: offsetWithin(card, rail).left - start, max: rail.scrollWidth - rail.clientWidth });
  }
  const scroller = el.closest<HTMLElement>("[data-nav-scroll]");
  if (!scroller) return steps;
  const row = el.closest<HTMLElement>("[data-nav-row]");
  const target = row && scroller.contains(row) ? row : el;
  const { top } = offsetWithin(target, scroller);
  const style = getComputedStyle(scroller);
  const padTop = parseFloat(style.scrollPaddingTop) || 0, padBottom = parseFloat(style.scrollPaddingBottom) || 0;
  const view = scroller.clientHeight, h = target.offsetHeight;
  let next: number;
  if (scroller.dataset.navScroll === "start") next = top - padTop;
  else if (scroller.dataset.navScroll === "center") next = top - (view - h) / 2;
  else {
    const s = scroller.scrollTop;
    if (top - padTop < s) next = top - padTop;
    else if (top + h + padBottom > s + view) next = top + h + padBottom - view;
    else return steps;
  }
  steps.push({ box: scroller, axis: "y", to: Math.max(0, next), max: scroller.scrollHeight - scroller.clientHeight });
  return steps;
}

const applyReveal = (steps: RevealStep[], smooth: boolean) =>
  steps.forEach((s) => (smooth ? glideScroll(s.box, s.axis, s.to, s.max) : (s.box[s.axis === "x" ? "scrollLeft" : "scrollTop"] = Math.max(0, Math.min(s.to, s.max)))));

export const reveal = (el: HTMLElement, smooth = true) => applyReveal(planReveal(el), smooth);

export function focusWhenReady(root: HTMLElement | null, { respectKeep = false } = {}) {
  let cancelled = false, frames = 0;
  const tick = () => {
    if (cancelled || !root?.isConnected) return;
    const active = document.activeElement;
    if (active instanceof HTMLElement && active !== document.body && ((root.contains(active) && isNavigable(active)) || (respectKeep && active.closest("[data-nav-keep]")))) return;
    const scope = activeScope();
    if (scope && !scope.contains(root) && !root.contains(scope)) return void (frames++ < 240 && requestAnimationFrame(tick));
    const target = landingIn(root);
    if (target) return focusEl(target, false);
    if (frames++ < 240) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  return () => void (cancelled = true);
}

export function installFocusMemory() {
  const onFocus = (e: FocusEvent) => e.target instanceof HTMLElement && remember(e.target);
  document.addEventListener("focusin", onFocus);
  return () => document.removeEventListener("focusin", onFocus);
}

const isTextInput = (el: Element) => el instanceof HTMLTextAreaElement || (el instanceof HTMLInputElement && !["button", "checkbox", "radio", "submit"].includes(el.type));

export function installPointerFocus() {
  const onMove = (e: PointerEvent) => {
    if (e.pointerType !== "mouse" || (!e.movementX && !e.movementY)) return;
    const hit = e.target instanceof Element ? e.target.closest(FOCUSABLE) : null;
    if (!(hit instanceof HTMLElement) || hit === document.activeElement || !isNavigable(hit) || isTextInput(hit)) return;
    const scope = activeScope();
    if (!scope || scope.contains(hit)) hit.focus({ preventScroll: true });
  };
  window.addEventListener("pointermove", onMove, { passive: true });
  return () => window.removeEventListener("pointermove", onMove);
}

export const ownsArrows = (target: EventTarget | null) =>
  target instanceof HTMLElement && (!!target.closest("[data-nav-own]") || target instanceof HTMLSelectElement || isTextInput(target));
