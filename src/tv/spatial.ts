/**
 * Spatial navigation: arrow keys (and a controller's D-pad, see gamepad.ts)
 * move focus to the nearest control on screen in that direction, the way a
 * TV remote does. Plain DOM — screens opt in with a few attributes:
 *
 *  - `data-nav-scope`   Focus stays inside the last (innermost / most recent)
 *                       visible scope: the shell, then any open menu or panel.
 *  - `data-nav-memory`  Remembers its last focused descendant, and goes back to
 *                       it when focus re-enters from outside. A shelf keeps its
 *                       place; leaving the navbar returns you to your card.
 *  - `data-nav-entry`   Where to land on entering a memory group that has no
 *                       memory yet (or whose memory has gone). With
 *                       `data-nav-prefer-entry`, always land there.
 *  - `data-nav-default` A screen's first focus.
 *  - `data-nav-home`    Within a scope, where focus belongs when it has to be
 *                       placed from nothing: the page on top, not the navbar.
 *  - `data-nav-lock-x`  Like a rail, left/right never leaves it (the navbar).
 *  - `data-nav-rail`    A sideways scroller: the focused card is pinned to its
 *                       start edge, so your eye stays put as the shelf slides.
 *  - `data-nav-scroll`  A vertical scroller: "start" brings the focused
 *                       `data-nav-row` to the top, "center" centres it.
 *  - `data-nav-group`   Up/down stay inside it while there's something that way
 *                       (rows of filter chips above a list: down goes to the
 *                       next row of chips, not into the list beside them).
 *  - `data-nav-loading` A row still loading: reachable by moving, never where
 *                       focus is first placed.
 *  - `data-nav-own`     Handles its own arrow keys (sliders and the like).
 *  - `data-nav-keep`    A new page leaves focus here (focusWhenReady's
 *                       `respectKeep`): the section tabs, the search field.
 */
import { glideScroll, glideTarget } from "./follow";

export type Dir = "up" | "down" | "left" | "right";

export const KEY_DIRS: Record<string, Dir> = {
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
};

const FOCUSABLE = "button, a[href], input, select, textarea, [tabindex]";
const memory = new WeakMap<Element, HTMLElement>();


export function isNavigable(el: Element): el is HTMLElement {
  if (!(el instanceof HTMLElement)) return false;
  if ((el as HTMLButtonElement).disabled || el.tabIndex < 0) return false;
  if (el.closest("[inert]")) return false;
  const r = el.getBoundingClientRect();
  return r.width > 0 && r.height > 0 && el.checkVisibility({ visibilityProperty: true });
}

/** Like isNavigable when candidates were already collected outside `[inert]` subtrees. */
function navigableInActiveTree(el: HTMLElement, r: DOMRect) {
  if ((el as HTMLButtonElement).disabled || el.tabIndex < 0) return false;
  if (!r.width || !r.height) return false;
  return el.checkVisibility({ visibilityProperty: true });
}

/**
 * Collects focusable elements inside `root` while skipping `[inert]` subtrees (such as background
 * `.tv-page[inert]` screens stacked under a Detail page) without double-scanning active subtrees.
 */
function focusablesIn(root: ParentNode): HTMLElement[] {
  if (root instanceof Element && root.closest("[inert]")) return [];
  const inerts = root.querySelectorAll("[inert]");
  if (inerts.length === 0) {
    const list = root.querySelectorAll(FOCUSABLE);
    const out: HTMLElement[] = [];
    for (let i = 0; i < list.length; i++) {
      const el = list[i];
      if (el instanceof HTMLElement) out.push(el);
    }
    return out;
  }
  const inertSet = new Set<Element>();
  const hasInertDescendant = new Set<Node>();
  for (let i = 0; i < inerts.length; i++) {
    const el = inerts[i];
    inertSet.add(el);
    for (let p: Node | null = el.parentNode; p && p !== root; p = p.parentNode) {
      if (hasInertDescendant.has(p)) break;
      hasInertDescendant.add(p);
    }
  }
  const out: HTMLElement[] = [];
  const collect = (node: Element) => {
    if (inertSet.has(node)) return;
    if (!hasInertDescendant.has(node)) {
      if (node instanceof HTMLElement && node.matches(FOCUSABLE)) out.push(node);
      const list = node.querySelectorAll(FOCUSABLE);
      for (let i = 0; i < list.length; i++) {
        const el = list[i];
        if (el instanceof HTMLElement) out.push(el);
      }
      return;
    }
    if (node instanceof HTMLElement && node.matches(FOCUSABLE)) out.push(node);
    for (let c = node.firstElementChild; c; c = c.nextElementSibling) collect(c);
  };
  if (root instanceof Element) {
    if (inertSet.has(root)) return out;
    if (root instanceof HTMLElement && root.matches(FOCUSABLE)) out.push(root);
    for (let c = root.firstElementChild; c; c = c.nextElementSibling) collect(c);
  } else {
    for (let c = root.firstElementChild; c; c = c.nextElementSibling) collect(c);
  }
  return out;
}

export function navigables(root: ParentNode): HTMLElement[] {
  return focusablesIn(root).filter((el) => navigableInActiveTree(el, el.getBoundingClientRect()));
}

/** The innermost visible scope: an open panel or menu beats the shell. */
export function activeScope(): HTMLElement | null {
  const list = document.querySelectorAll<HTMLElement>("[data-nav-scope]");
  for (let i = list.length - 1; i >= 0; i--) {
    const s = list[i];
    if (!s.closest("[inert]") && s.checkVisibility({ visibilityProperty: true })) return s;
  }
  return null;
}

/** Record focus for every memory group around the focused element. */
export function remember(el: HTMLElement) {
  for (let g = el.parentElement?.closest("[data-nav-memory]"); g; g = g.parentElement?.closest("[data-nav-memory]")) {
    memory.set(g, el);
  }
}

/**
 * Where focus should land inside `root`: where you last were, else the
 * screen's default, an entry point, or the first control. With
 * `data-nav-prefer-entry` (the navbar: land on the current tab) the entry
 * point comes first.
 */
export function landingIn(root: Element): HTMLElement | null {
  // The shell defers to the page you're on (not, say, the navbar's current tab).
  const home = root.querySelector("[data-nav-home]");
  if (home && home !== root) {
    const inHome = landingIn(home);
    if (inHome) return inHome;
  }
  // A loading row can take focus when moved to, but focus is never placed on one from nothing.
  const first = (sel: string) => {
    const list = root.querySelectorAll(sel);
    for (let i = 0; i < list.length; i++) {
      const el = list[i];
      if (!el.hasAttribute("data-nav-loading") && isNavigable(el)) return el;
    }
    return null;
  };
  const firstNavigable = (skipLoading: boolean) => {
    const list = focusablesIn(root);
    for (let i = 0; i < list.length; i++) {
      const el = list[i];
      if (skipLoading && el.hasAttribute("data-nav-loading")) continue;
      if (navigableInActiveTree(el, el.getBoundingClientRect())) return el;
    }
    return null;
  };
  const remembered = memory.get(root);
  const recalled = remembered?.isConnected && root.contains(remembered) && isNavigable(remembered) ? remembered : null;
  if (root.hasAttribute("data-nav-prefer-entry")) {
    return first("[data-nav-entry]") ?? recalled ?? firstNavigable(false);
  }
  const direct = recalled ?? first("[data-nav-default]") ?? first("[data-nav-entry]");
  if (direct) return direct;
  return firstNavigable(true);
}

// --- Geometry ---------------------------------------------------------------

/** Distance between two ranges on one axis; 0 when they overlap. */
const gap = (a1: number, a2: number, b1: number, b2: number) => Math.max(0, b1 - a2, a1 - b2);

/**
 * How good a move from `a` to `b` is in `dir` (lower is better), or Infinity
 * if `b` isn't that way. Mostly distance along the axis; sitting off to the
 * side (no overlap) costs three times as much, so moving down from a card
 * lands on the card below it rather than a nearer one diagonally.
 */
function score(a: DOMRect, b: DOMRect, dir: Dir) {
  const acx = (a.left + a.right) / 2;
  const acy = (a.top + a.bottom) / 2;
  const bcx = (b.left + b.right) / 2;
  const bcy = (b.top + b.bottom) / 2;
  let along: number;
  let side: number;
  let drift: number;
  switch (dir) {
    case "right":
      if (bcx <= acx || b.left < acx) return Infinity;
      along = Math.max(0, b.left - a.right);
      side = gap(a.top, a.bottom, b.top, b.bottom);
      drift = Math.abs(bcy - acy);
      break;
    case "left":
      if (bcx >= acx || b.right > acx) return Infinity;
      along = Math.max(0, a.left - b.right);
      side = gap(a.top, a.bottom, b.top, b.bottom);
      drift = Math.abs(bcy - acy);
      break;
    case "down":
      if (bcy <= acy || b.top < acy) return Infinity;
      along = Math.max(0, b.top - a.bottom);
      side = gap(a.left, a.right, b.left, b.right);
      drift = Math.abs(bcx - acx);
      break;
    case "up":
      if (bcy >= acy || b.bottom > acy) return Infinity;
      along = Math.max(0, a.top - b.bottom);
      side = gap(a.left, a.right, b.left, b.right);
      drift = Math.abs(bcx - acx);
      break;
  }
  return along + side * 3 + drift * 0.05;
}

/**
 * The best control in `dir` from `from`, among `candidates`. Inside a `data-nav-group`, up and
 * down look there first (test report 1, item 7): a short row of chips beside a wide list would
 * otherwise lose to the list, which sits right under every chip. With `accept`, a candidate counts
 * only if it passes, and only those that would win are asked (move: every control on the page,
 * checked for being navigable only when it's the best yet, #36).
 */
export function nearest(from: HTMLElement, candidates: HTMLElement[], dir: Dir, accept?: (el: HTMLElement, box: DOMRect) => boolean) {
  const boxes = new Map<Element, DOMRect>();
  const boxOf = (el: Element) => {
    let r = boxes.get(el);
    if (!r) boxes.set(el, (r = el.getBoundingClientRect()));
    return r;
  };
  const horizontal = dir === "left" || dir === "right";
  const group = horizontal ? null : from.closest("[data-nav-group]");
  if (group) {
    const inside = nearestOf(
      from,
      candidates.filter((c) => group.contains(c)),
      dir,
      boxOf,
      accept,
    );
    if (inside) return inside;
  }
  return nearestOf(from, candidates, dir, boxOf, accept);
}

function nearestOf(
  from: HTMLElement,
  candidates: HTMLElement[],
  dir: Dir,
  boxOf: (el: Element) => DOMRect,
  accept?: (el: HTMLElement, box: DOMRect) => boolean,
): HTMLElement | null {
  const a = boxOf(from);
  const horizontal = dir === "left" || dir === "right";
  // At the end of a shelf (or the navbar, or a cast strip), left/right stops — it never jumps to another row.
  const inRail = horizontal && !!from.closest("[data-nav-rail], [data-nav-lock-x], .tv .people");
  const fromRow = inRail ? from.closest("[data-nav-row]") : null;
  // Fast path: when moving horizontally inside a shelf row, only candidates inside that row can match.
  const pool = fromRow ? candidates.filter((el) => fromRow.contains(el)) : candidates;
  let best: HTMLElement | null = null;
  let bestScore = Infinity;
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

/**
 * Up or down to a card in another shelf (`data-nav-row`) lands in the shelf next to this one, on its
 * nearest card (#42): the sideways cost in score() would otherwise let a further shelf whose cards
 * line up beat a shorter one in between. Shelves nearer than the winner's are tried nearest first;
 * one with nothing `accept` takes is passed over.
 */
function adjacentRow(
  from: HTMLElement,
  best: HTMLElement,
  candidates: HTMLElement[],
  dir: Dir,
  boxOf: (el: Element) => DOMRect,
  accept?: (el: HTMLElement, box: DOMRect) => boolean,
): HTMLElement | null {
  const bestRow = best.closest("[data-nav-row]");
  if (!bestRow || bestRow.contains(from)) return best;
  const a = boxOf(from);
  const distance = (row: Element) => {
    const r = boxOf(row);
    if (dir === "down") return r.top >= (a.top + a.bottom) / 2 ? r.top - a.bottom : Infinity;
    return r.bottom <= (a.top + a.bottom) / 2 ? a.top - r.bottom : Infinity;
  };
  const limit = distance(bestRow);
  // Each shelf's box is read once; null: not nearer than the winner's.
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
  const rows = [...nearer.values()].filter((r) => r !== null).sort((x, y) => x.distance - y.distance);
  for (const row of rows) {
    const hit = nearestOf(from, row.cards, dir, boxOf, accept);
    if (hit) return hit;
  }
  return best;
}

/**
 * Entering a memory group from outside goes back to where you were in it.
 * The outermost group wins: coming down from the navbar restores the page's
 * last card, not just the right shelf.
 */
function resolveEntry(from: HTMLElement, target: HTMLElement) {
  let entered: Element | null = null;
  for (let g = target.closest("[data-nav-memory]"); g; g = g.parentElement?.closest("[data-nav-memory]") ?? null) {
    if (!g.contains(from)) entered = g;
  }
  return (entered && landingIn(entered)) ?? target;
}

// --- Moving -----------------------------------------------------------------

/** O(1) horizontal move inside a single-row `[data-nav-rail]`, or scoped to `[data-nav-lock-x]` / `.tv .people`. */
function tryHorizontalRailMove(current: HTMLElement, scope: HTMLElement, dir: "left" | "right"): HTMLElement | null | undefined {
  const rail = current.closest<HTMLElement>("[data-nav-rail], [data-nav-lock-x], .tv .people");
  if (!rail || !scope.contains(rail)) return undefined;
  // Direct-child fast path for `[data-nav-rail]`: cards are flex siblings in DOM order.
  if (rail.hasAttribute("data-nav-rail") && current.parentElement === rail) {
    const a = current.getBoundingClientRect();
    const acx = (a.left + a.right) / 2;
    let sib = dir === "right" ? current.nextElementSibling : current.previousElementSibling;
    while (sib) {
      const candidate =
        sib instanceof HTMLElement && sib.matches(FOCUSABLE) ? sib : sib.querySelector<HTMLElement>(FOCUSABLE);
      if (candidate && !(candidate as HTMLButtonElement).disabled && candidate.tabIndex >= 0 && !candidate.hasAttribute("inert")) {
        const b = candidate.getBoundingClientRect();
        if (b.width > 0 && b.height > 0 && candidate.checkVisibility({ visibilityProperty: true })) {
          const bcx = (b.left + b.right) / 2;
          const sameRow = gap(a.top, a.bottom, b.top, b.bottom) === 0;
          const rightWay = dir === "right" ? bcx > acx && b.left >= acx : bcx < acx && b.right <= acx;
          if (sameRow && rightWay) return candidate;
          // Non-standard layout (e.g. RTL or wrapped rail): fall back to geometry within this rail.
          return nearest(current, focusablesIn(rail), dir, navigableInActiveTree);
        }
      }
      sib = dir === "right" ? sib.nextElementSibling : sib.previousElementSibling;
    }
    // Reached the start/end of a horizontal rail: stop here (never jump to another row).
    return null;
  }
  // Navbar (`data-nav-lock-x`), cast strip (`.tv .people`), or nested rail child: scan only this container.
  return nearest(current, focusablesIn(rail), dir, navigableInActiveTree);
}

/** O(R) vertical move between `[data-nav-rail]` rows inside `[data-nav-scroll]` with O(1) memory recall. */
function tryVerticalRowMove(current: HTMLElement, scope: HTMLElement, dir: "up" | "down"): HTMLElement | undefined {
  const fromRail = current.closest<HTMLElement>("[data-nav-rail]");
  if (!fromRail) return undefined;
  const fromRow = fromRail.closest<HTMLElement>("[data-nav-row]");
  const scroller = fromRow?.closest<HTMLElement>("[data-nav-scroll]");
  if (!fromRow || !scroller || !scope.contains(scroller)) return undefined;
  const group = current.closest("[data-nav-group]");
  if (group && fromRow.contains(group)) return undefined;

  const rows = scroller.querySelectorAll<HTMLElement>("[data-nav-row]");
  let idx = -1;
  for (let i = 0; i < rows.length; i++) {
    if (rows[i] === fromRow) {
      idx = i;
      break;
    }
  }
  if (idx < 0) return undefined;

  const a = current.getBoundingClientRect();
  const acy = (a.top + a.bottom) / 2;
  const step = dir === "down" ? 1 : -1;
  for (let i = idx + step; i >= 0 && i < rows.length; i += step) {
    const row = rows[i];
    if (row.closest("[inert]") || !row.checkVisibility({ visibilityProperty: true })) continue;
    const rr = row.getBoundingClientRect();
    if (!rr.width || !rr.height) continue;
    if (dir === "down" ? rr.top < acy : rr.bottom > acy) continue;

    // Memory shortcut: a `data-nav-memory` shelf resolves via `landingIn(row)` (remembered card or first card)
    // in O(1) without measuring all cards in the shelf. Falls through for loading-only rows (`TvSkeletonRail`).
    if (row.hasAttribute("data-nav-memory")) {
      const landed = landingIn(row);
      if (landed) return landed;
    }
    const rowCandidates = focusablesIn(row);
    const hit = nearest(current, rowCandidates, dir, navigableInActiveTree);
    if (hit) return hit;
  }
  // At the top/bottom edge of the scroller: fall back to full scope (e.g. moving up into TvNav).
  return undefined;
}

/**
 * Move focus one step in `dir`. Returns false when there's nowhere to go. The page follows with
 * one glide that a held stick or D-pad keeps steering (follow.ts): neither a restarted smooth
 * scroll per step, which juddered, nor an instant jump per row (test report 1 and re-test, item 20).
 */
export function move(dir: Dir): boolean {
  const scope = activeScope();
  if (!scope) return false;
  const current = document.activeElement;
  if (!(current instanceof HTMLElement) || current === document.body || !scope.contains(current)) {
    const first = landingIn(scope);
    if (first) focusEl(first);
    return !!first;
  }
  if (dir === "left" || dir === "right") {
    const railHit = tryHorizontalRailMove(current, scope, dir);
    if (railHit !== undefined) {
      if (!railHit) return false;
      focusEl(resolveEntry(current, railHit));
      return true;
    }
  } else {
    const rowHit = tryVerticalRowMove(current, scope, dir);
    if (rowHit) {
      // `tryVerticalRowMove` already resolved `data-nav-memory` on the target row inside the same scroller;
      // only run `resolveEntry` if an outer memory group outside `row` was entered.
      const outerMem = rowHit.closest("[data-nav-row]")?.parentElement?.closest("[data-nav-memory]");
      focusEl(outerMem && !outerMem.contains(current) ? resolveEntry(current, rowHit) : rowHit);
      return true;
    }
  }
  // Each control's box is read once, and only a would-be winner is checked further: on a page of
  // shelves that's hundreds of controls, every step of a held direction (#36).
  const all = focusablesIn(scope);
  const target = nearest(current, all, dir, navigableInActiveTree);
  if (!target) return false;
  focusEl(resolveEntry(current, target));
  return true;
}

/**
 * Focus was on something that's going away (a loading row whose cards arrived): once the page has
 * drawn the new content, focus what now sits nearest to where it was.
 */
export function refocusNear(place: DOMRect) {
  requestAnimationFrame(() => {
    const active = document.activeElement;
    if (active instanceof HTMLElement && active !== document.body) return;
    const scope = activeScope();
    if (!scope) return;
    let best: HTMLElement | null = null;
    let bestDistance = Infinity;
    for (const el of navigables(scope)) {
      const r = el.getBoundingClientRect();
      const d = Math.hypot(r.left - place.left, r.top - place.top);
      if (d < bestDistance) {
        bestDistance = d;
        best = el;
      }
    }
    if (best) focusEl(best, false);
  });
}

/** Focus without the browser's jump-scroll, then glide it into place. */
export function focusEl(el: HTMLElement, smooth = true) {
  // Outside Library's `layout="shelves"` (where `.tv-shelf-info` toggles `display: none` on `:focus-within`),
  // read layout offsets BEFORE `el.focus()` dirties `:focus`/`:has()` styles, avoiding a second synchronous reflow.
  if (!el.closest('.tv-browse[data-layout="shelves"]')) {
    const plan = planReveal(el);
    el.focus({ preventScroll: true });
    applyReveal(plan, smooth);
    return;
  }
  el.focus({ preventScroll: true });
  reveal(el, smooth);
}

/** Offset of `el` within a positioned ancestor, ignoring transforms (a focused card's scale). */
function offsetWithin(el: HTMLElement, ancestor: HTMLElement) {
  let left = 0;
  let top = 0;
  let node: HTMLElement | null = el;
  while (node && node !== ancestor) {
    left += node.offsetLeft;
    top += node.offsetTop;
    const parent = node.offsetParent as HTMLElement | null;
    // Not positioned relative to the ancestor: fall back to on-screen geometry.
    if (parent && !ancestor.contains(parent) && parent !== ancestor) {
      const a = ancestor.getBoundingClientRect();
      const r = el.getBoundingClientRect();
      return { left: r.left - a.left + ancestor.scrollLeft, top: r.top - a.top + ancestor.scrollTop };
    }
    node = parent;
  }
  return { left, top };
}

type ScrollPadding = { key: string; start: number; top: number; bottom: number };
const scrollPaddingCache = new WeakMap<HTMLElement, ScrollPadding>();

function scrollPaddingOf(el: HTMLElement): ScrollPadding {
  const key = `${window.innerWidth}x${window.innerHeight}`;
  const cached = scrollPaddingCache.get(el);
  if (cached && cached.key === key) return cached;
  const style = getComputedStyle(el);
  const next: ScrollPadding = {
    key,
    start: parseFloat(style.scrollPaddingInlineStart) || 0,
    top: parseFloat(style.scrollPaddingTop) || 0,
    bottom: parseFloat(style.scrollPaddingBottom) || 0,
  };
  scrollPaddingCache.set(el, next);
  return next;
}

type RevealStep = { box: HTMLElement; axis: "x" | "y"; from: number; to: number; max: number };

function planReveal(el: HTMLElement): RevealStep[] {
  const steps: RevealStep[] = [];
  const rail = el.closest<HTMLElement>("[data-nav-rail], .tv .people");
  if (rail) {
    let card: HTMLElement | null = el;
    while (card && card.parentElement !== rail) card = card.parentElement;
    if (card) {
      const { start } = scrollPaddingOf(rail);
      const from = rail.scrollLeft;
      const max = Math.max(0, rail.scrollWidth - rail.clientWidth);
      const to = Math.max(0, Math.min(offsetWithin(card, rail).left - start, max));
      if (Math.abs(to - from) >= 0.5 || glideTarget(rail, "x") !== undefined) {
        steps.push({ box: rail, axis: "x", from, to, max });
      }
    }
  }

  const scroller = el.closest<HTMLElement>("[data-nav-scroll]");
  if (!scroller) return steps;
  const row = el.closest<HTMLElement>("[data-nav-row]");
  const target = row && scroller.contains(row) ? row : el;
  const { top } = offsetWithin(target, scroller);
  const { top: padTop, bottom: padBottom } = scrollPaddingOf(scroller);
  const view = scroller.clientHeight;
  const h = target.offsetHeight;
  const from = scroller.scrollTop;
  let next: number;
  switch (scroller.dataset.navScroll) {
    case "start":
      next = top - padTop;
      break;
    case "center":
      next = top - (view - h) / 2;
      break;
    default: {
      if (top - padTop < from) next = top - padTop;
      else if (top + h + padBottom > from + view) next = top + h + padBottom - view;
      else return steps;
    }
  }
  const max = Math.max(0, scroller.scrollHeight - view);
  const to = Math.max(0, Math.min(next, max));
  if (Math.abs(to - from) >= 0.5 || glideTarget(scroller, "y") !== undefined) {
    steps.push({ box: scroller, axis: "y", from, to, max });
  }
  return steps;
}

function applyReveal(steps: RevealStep[], smooth: boolean) {
  for (const s of steps) {
    if (smooth) glideScroll(s.box, s.axis, s.to, s.max, s.from);
    else s.box[s.axis === "x" ? "scrollLeft" : "scrollTop"] = Math.max(0, Math.min(s.to, s.max));
  }
}

/** Bring a newly focused control into place: pinned in its shelf, its row where the screen wants it. */
export function reveal(el: HTMLElement, smooth = true) {
  // Smooth: our own glide (follow.ts), which a held direction keeps heading on instead of restarting.
  applyReveal(planReveal(el), smooth);
}

const pendingFocusByRoot = new WeakMap<HTMLElement, () => void>();
const FOCUS_READY_TIMEOUT_MS = 4000;

/**
 * Put focus somewhere sensible inside `root` once it has something to focus
 * (screens fill in as data arrives); gives up after a few seconds. With
 * `respectKeep`, it also leaves focus alone while it's somewhere marked
 * `data-nav-keep` — switching sections from the navbar keeps you there.
 *
 * Uses a MutationObserver (with a coalesced rAF check) instead of a 240-frame
 * polling loop so idle/loading screens burn zero CPU/layout work while waiting.
 */
export function focusWhenReady(root: HTMLElement | null, { respectKeep = false } = {}) {
  if (!root) return () => {};
  // Cancel any stale watcher on the same root (callers inside rAF often discard the returned cancel).
  pendingFocusByRoot.get(root)?.();

  let cancelled = false;
  let raf = 0;
  let rootObs: MutationObserver | null = null;
  let scopeObs: MutationObserver | null = null;
  let cutoff = 0;

  const cancel = () => {
    if (cancelled) return;
    cancelled = true;
    if (raf) cancelAnimationFrame(raf);
    raf = 0;
    if (cutoff) window.clearTimeout(cutoff);
    cutoff = 0;
    rootObs?.disconnect();
    rootObs = null;
    scopeObs?.disconnect();
    scopeObs = null;
    if (pendingFocusByRoot.get(root) === cancel) pendingFocusByRoot.delete(root);
  };
  pendingFocusByRoot.set(root, cancel);

  const schedule = () => {
    if (cancelled || raf) return;
    raf = requestAnimationFrame(attempt);
  };

  const watch = (blockedByScope: boolean) => {
    if (cancelled || typeof MutationObserver === "undefined") return;
    if (!rootObs) {
      rootObs = new MutationObserver(schedule);
      rootObs.observe(root, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ["disabled", "inert", "hidden", "data-nav-loading", "data-nav-default", "data-nav-entry"],
      });
    }
    if (blockedByScope && !scopeObs && document.body) {
      scopeObs = new MutationObserver(schedule);
      scopeObs.observe(document.body, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ["inert", "data-nav-scope"],
      });
    }
  };

  const attempt = () => {
    raf = 0;
    if (cancelled || !root.isConnected) return cancel();
    const active = document.activeElement;
    if (active instanceof HTMLElement && active !== document.body) {
      if (root.contains(active) && isNavigable(active)) return cancel();
      if (respectKeep && active.closest("[data-nav-keep]")) return cancel();
    }
    // Wait while a panel or menu above this root has the focus scope.
    const scope = activeScope();
    if (scope && !scope.contains(root) && !root.contains(scope)) {
      watch(true);
      return;
    }
    const target = landingIn(root);
    if (target) {
      cancel();
      focusEl(target, false);
      return;
    }
    watch(false);
  };

  cutoff = window.setTimeout(cancel, FOCUS_READY_TIMEOUT_MS);
  schedule();
  return cancel;
}

/** Tracks focus for memory groups. Install once. */
export function installFocusMemory() {
  const onFocus = (e: FocusEvent) => e.target instanceof HTMLElement && remember(e.target);
  document.addEventListener("focusin", onFocus);
  return () => document.removeEventListener("focusin", onFocus);
}

/**
 * The mouse highlights what it rests on, the way the arrows do, so pointing
 * and the remote meet in one place: hover a card and it lifts, and the arrows
 * carry on from there. Only real movement counts (a card sliding under a
 * still cursor doesn't steal focus), and nothing scrolls to meet the pointer.
 */
export function installPointerFocus() {
  let pendingTarget: EventTarget | null = null;
  let lastChecked: Element | null = null;
  let raf = 0;

  const flush = () => {
    raf = 0;
    const target = pendingTarget;
    pendingTarget = null;
    const hit = target instanceof Element ? target.closest(FOCUSABLE) : null;
    if (!(hit instanceof HTMLElement)) {
      lastChecked = null;
      return;
    }
    if (hit === document.activeElement || hit === lastChecked) return;
    lastChecked = hit;
    // Cheap non-layout checks before getBoundingClientRect / checkVisibility / activeScope.
    if ((hit as HTMLButtonElement).disabled || hit.tabIndex < 0) return;
    // Text fields would summon typing; sliders take the arrows.
    if (hit instanceof HTMLTextAreaElement || (hit instanceof HTMLInputElement && !["button", "checkbox", "radio", "submit"].includes(hit.type))) return;
    if (hit.closest("[inert]") || !isNavigable(hit)) return;
    // Under an open menu or panel, the page doesn't react.
    const scope = activeScope();
    if (scope && !scope.contains(hit)) return;
    hit.focus({ preventScroll: true });
  };

  const onMove = (e: PointerEvent) => {
    if (e.pointerType !== "mouse" || (!e.movementX && !e.movementY)) return;
    pendingTarget = e.target;
    if (!raf) raf = requestAnimationFrame(flush);
  };
  const clearCache = () => {
    lastChecked = null;
  };
  window.addEventListener("pointermove", onMove, { passive: true });
  document.addEventListener("focusin", clearCache);
  return () => {
    if (raf) cancelAnimationFrame(raf);
    window.removeEventListener("pointermove", onMove);
    document.removeEventListener("focusin", clearCache);
  };
}

/** Whether the focused element wants the arrow keys for itself. */
export function ownsArrows(target: EventTarget | null) {
  if (!(target instanceof HTMLElement)) return false;
  if (target.closest("[data-nav-own]")) return true;
  if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) return true;
  return target instanceof HTMLInputElement && !["button", "checkbox", "radio", "submit"].includes(target.type);
}
